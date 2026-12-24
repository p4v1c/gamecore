//! Starting other programs: never one of the current folder, never with our passwords, never for ever.

use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use platform::Answer;

/// Read once at the start of the installer, and hidden from what it starts.
pub const WEB_PASSWORD: &str = "GAMECORE_SETUP_WEB_PASSWORD";
pub const LOGON_PASSWORD: &str = "GAMECORE_LOGON_PASSWORD";

/// For what a program that has ended left in its pipes. A child of it may go on writing for ever.
const LAST_WORDS: Duration = Duration::from_secs(3);

/// Somebody closed the wizard and meant it.
static IS_STOPPED: AtomicBool = AtomicBool::new(false);

/// Ends the program that runs, with all it started, and lets no other one begin.
pub fn stop() {
    IS_STOPPED.store(true, Ordering::SeqCst);
}

/// # Errors
/// A name without its folder: Windows looks for it in the current folder first, and the installer has every
/// right on this PC.
pub fn command(program: &Path) -> Result<Command> {
    if !program.is_absolute() {
        bail!("{} is not a full path", program.display());
    }
    let mut command = Command::new(program);
    command.env_remove(WEB_PASSWORD).env_remove(LOGON_PASSWORD);
    Ok(command)
}

/// Runs it to its end and hands over its lines as they come: a download takes minutes.
pub fn run(command: &mut Command, limit: Duration, on_line: &mut dyn FnMut(&str)) -> Result<Answer> {
    run_unless(&IS_STOPPED, command, limit, on_line)
}

fn run_unless(
    is_stopped: &AtomicBool,
    command: &mut Command,
    limit: Duration,
    on_line: &mut dyn FnMut(&str),
) -> Result<Answer> {
    let program = command.get_program().to_string_lossy().into_owned();
    if is_stopped.load(Ordering::SeqCst) {
        bail!("{program} was not started: the installer was closed");
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    own_group(command);
    let mut child = command.spawn().with_context(|| program.clone())?;
    let (lines, heard) = mpsc::channel();
    for (pipe, is_error) in [
        (child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>), false),
        (child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>), true),
    ] {
        let lines = lines.clone();
        // Not joined: a grandchild may hold the pipe open for ever.
        thread::spawn(move || {
            let Some(pipe) = pipe else { return };
            for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                let _ = lines.send((is_error, String::from_utf8_lossy(&line).trim_end().to_owned()));
            }
        });
    }
    drop(lines);

    let end = Instant::now() + limit;
    let (mut stdout, mut stderr) = (String::new(), String::new());
    let mut keep = |(is_error, line): (bool, String)| {
        on_line(&line);
        let kept = if is_error { &mut stderr } else { &mut stdout };
        kept.push_str(&line);
        kept.push('\n');
    };
    let status = loop {
        let line = heard.recv_timeout(Duration::from_millis(50));
        let is_quiet = line.is_err();
        if let Ok(line) = line {
            keep(line);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if is_quiet {
            thread::sleep(Duration::from_millis(5));
        }
        if is_stopped.load(Ordering::SeqCst) {
            end_tree(&mut child);
            bail!("{program} was ended: the installer was closed");
        }
        if Instant::now() > end {
            end_tree(&mut child);
            bail!("{program} did not end within {} s", limit.as_secs());
        }
    };
    let end = Instant::now() + LAST_WORDS;
    while Instant::now() < end
        && let Ok(line) = heard.recv_timeout(Duration::from_millis(50))
    {
        keep(line);
    }
    Ok(Answer { code: status.code(), stdout, stderr })
}

#[cfg(target_os = "linux")]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn own_group(_command: &mut Command) {}

/// The program and all it started.
#[cfg(target_os = "linux")]
fn end_tree(child: &mut Child) {
    if let Some(group) = i32::try_from(child.id()).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.wait();
}

#[cfg(windows)]
fn end_tree(child: &mut Child) {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let taskkill = Path::new(&windows).join(r"System32\taskkill.exe");
    let _ = Command::new(taskkill).args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R21
    #[test]
    fn a_program_without_its_folder_is_refused() {
        for name in ["tool", "./tool", "bin/tool"] {
            assert!(command(Path::new(name)).is_err(), "{name}");
        }
    }

    // spec 11 R19
    #[test]
    fn our_passwords_do_not_reach_what_we_start() {
        let program = std::env::current_exe().unwrap();
        let hidden: Vec<_> = command(&program)
            .unwrap()
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.is_none()))
            .collect();
        assert_eq!(hidden, [(LOGON_PASSWORD.into(), true), (WEB_PASSWORD.into(), true)]);
    }

    #[cfg(target_os = "linux")]
    mod on_linux {
        use super::*;

        fn shell(script: &str) -> Command {
            let mut shell = command(Path::new("/bin/sh")).unwrap();
            shell.args(["-c", script]);
            shell
        }

        #[test]
        fn lines_come_as_they_are_written() {
            let mut lines = Vec::new();
            let answer = run(
                &mut shell("echo one; echo two; echo bad >&2; exit 3"),
                Duration::from_secs(5),
                &mut |line| {
                    lines.push(line.to_owned());
                },
            )
            .unwrap();
            lines.sort();
            assert_eq!(lines, ["bad", "one", "two"]);
            assert_eq!((answer.code, answer.complaint().as_str()), (Some(3), "bad"));
        }

        // spec 11 R115
        #[test]
        fn closing_the_installer_ends_what_it_started_and_starts_nothing_more() {
            let folder = tempfile::tempdir().unwrap();
            let mark = folder.path().join("alive");
            let script = format!("echo begun; (sleep 1; echo x > '{}') & sleep 30", mark.display());
            let is_stopped = AtomicBool::new(false);
            let long = Duration::from_secs(20);
            let ended = run_unless(&is_stopped, &mut shell(&script), long, &mut |_| {
                is_stopped.store(true, Ordering::SeqCst);
            });
            assert!(ended.unwrap_err().to_string().contains("was closed"));
            assert!(run_unless(&is_stopped, &mut shell("echo x"), long, &mut |_| {}).is_err());
            thread::sleep(Duration::from_millis(1300));
            assert!(!mark.exists());
        }

        #[test]
        fn one_that_never_ends_is_ended_with_its_children() {
            let folder = tempfile::tempdir().unwrap();
            let mark = folder.path().join("alive");
            let script = format!("(sleep 1; echo x > '{}') & sleep 30", mark.display());
            let start = Instant::now();
            assert!(run(&mut shell(&script), Duration::from_millis(200), &mut |_| {}).is_err());
            thread::sleep(Duration::from_millis(1300));
            assert!(!mark.exists() && start.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn a_child_that_goes_on_talking_does_not_hold_its_parent() {
            let script = "(for i in $(seq 900); do echo x; sleep 0.01; done) & echo mine; exit 0";
            let start = Instant::now();
            let answer = run(&mut shell(script), Duration::from_secs(8), &mut |_| {}).unwrap();
            assert!(answer.is_success() && answer.stdout.contains("mine"));
            assert!(start.elapsed() < Duration::from_secs(7), "{:?}", start.elapsed());
        }
    }
}
