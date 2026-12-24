//! `gamecore-setup addon <...>`, and how long it may take. Everything here blocks.

use std::{
    env::consts::EXE_SUFFIX,
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use platform::ask;
use serde_json::Value;

use crate::{
    App,
    foundation::{Error, errors::Result},
};

const LOOK_EVERY: Duration = Duration::from_millis(100);
/// For what a program that has ended left in its pipe. A program it started may hold the pipe for ever.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// And such a program may never be silent. Enough to hear a full pipe.
const LONGEST_END: Duration = Duration::from_secs(5);
/// A longer one comes in pieces.
const LONGEST_LINE: u64 = 8 * 1024;
/// Lines that wait to be heard. Then the pipe fills, and the command waits.
const WAITING_LINES: usize = 64;

/// The folders are told, not guessed: a wrong one would be written in the service of every addon.
pub fn addon_command(app: &App, args: &[&str]) -> Command {
    let roots = app.paths.roots();
    let mut command = Command::new(roots.root.join("bin").join(format!("gamecore-setup{EXE_SUFFIX}")));
    command
        .arg("addon")
        .args(args)
        .env("GAMECORE_PATH", &roots.root)
        .env("GAMECORE_DATA", &roots.data)
        .env("GAMECORE_BACKEND_PORT", app.config.port.to_string());
    command
}

/// Its own answer to `list --json`. It may have to fetch the list first.
pub fn available(app: &App, limit: Duration) -> Result<Value> {
    let answer = ask(&mut addon_command(app, &["list", "--json"]), limit)
        .map_err(|error| Error::unavailable(format!("gamecore-addon CLI unavailable: {error}")))?;
    let failed = |why: &str| Error::unavailable(format!("gamecore-addon list failed: {why}"));
    if !answer.is_success() {
        return Err(failed(&answer.complaint()));
    }
    serde_json::from_str(&answer.stdout).map_err(|error| failed(&error.to_string()))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Well,
    Badly,
    TooLate,
    NotStarted(String),
}

/// Gives each line as it comes. `limit` is for reading and waiting together: a program that hangs never
/// closes its pipe, and a limit on its end alone would not be looked at.
pub fn follow(mut command: Command, limit: Duration, on_line: &dyn Fn(String)) -> Ended {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Ended::NotStarted(error.to_string()),
    };
    let (lines, heard) = mpsc::sync_channel(WAITING_LINES);
    read(child.stdout.take(), lines.clone());
    read(child.stderr.take(), lines);
    let end = Instant::now() + limit;
    loop {
        match heard.recv_timeout(LOOK_EVERY) {
            Ok(line) => on_line(line),
            Err(RecvTimeoutError::Timeout) => {}
            // It closed both pipes and goes on.
            Err(RecvTimeoutError::Disconnected) => thread::sleep(LOOK_EVERY),
        }
        if Instant::now() > end {
            stop(&mut child);
            return Ended::TooLate;
        }
        if let Ok(Some(status)) = child.try_wait() {
            let last = Instant::now() + LONGEST_END;
            while Instant::now() < last
                && let Ok(line) = heard.recv_timeout(LAST_WORDS)
            {
                on_line(line);
            }
            return if status.success() { Ended::Well } else { Ended::Badly };
        }
    }
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// On a thread that nobody waits for.
fn read(pipe: Option<impl Read + Send + 'static>, lines: mpsc::SyncSender<String>) {
    thread::spawn(move || {
        let Some(pipe) = pipe else { return };
        let mut pipe = BufReader::new(pipe);
        let mut line = Vec::new();
        while (&mut pipe).take(LONGEST_LINE).read_until(b'\n', &mut line).is_ok_and(|length| length > 0) {
            if lines.send(String::from_utf8_lossy(&line).trim_end().to_owned()).is_err() {
                return;
            }
            line.clear();
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::mixed_attributes_style)]
    // They run a shell script.
    #![cfg(unix)]

    use std::sync::Mutex;

    use super::*;

    fn run(script: &str, limit: Duration) -> (Ended, Vec<String>) {
        let lines = Mutex::new(Vec::new());
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        let ended = follow(command, limit, &|line| lines.lock().unwrap().push(line));
        (ended, lines.into_inner().unwrap())
    }

    #[test]
    fn every_line_is_heard_and_the_end_is_told() {
        let (ended, mut lines) = run("echo one; echo two >&2; printf three", Duration::from_secs(10));
        lines.sort();
        assert_eq!((ended, lines), (Ended::Well, vec!["one".into(), "three".into(), "two".into()]));
        assert_eq!(run("exit 3", Duration::from_secs(10)).0, Ended::Badly);
        let missing = follow(Command::new("/no/such/program"), Duration::from_secs(1), &|_| {});
        assert!(matches!(missing, Ended::NotStarted(_)));
    }

    // spec 01 R64
    #[test]
    fn one_that_hangs_with_its_output_open_is_stopped_at_the_limit() {
        let start = Instant::now();
        let (ended, lines) = run("echo asking; exec sleep 60", Duration::from_millis(300));
        assert_eq!((ended, lines), (Ended::TooLate, vec!["asking".to_owned()]));
        // Nor does one that never stops speaking.
        assert_eq!(run("exec yes", Duration::from_millis(300)).0, Ended::TooLate);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_program_left_behind_with_the_pipe_does_not_hold_the_end() {
        let start = Instant::now();
        let (ended, lines) = run("echo done; sleep 5 & exit 0", Duration::from_secs(30));
        assert_eq!((ended, lines), (Ended::Well, vec!["done".to_owned()]));
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
    }

    #[test]
    fn a_program_left_behind_that_never_stops_speaking_does_not_either() {
        let start = Instant::now();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "timeout 25 yes left & sleep 0.3; exit 0"]);
        // Slower than it speaks: there is always one line more.
        let slow = |_| thread::sleep(Duration::from_millis(1));
        assert_eq!(follow(command, Duration::from_secs(30), &slow), Ended::Well);
        assert!(start.elapsed() < LONGEST_END + Duration::from_secs(5), "{:?}", start.elapsed());
    }

    #[test]
    fn a_command_that_speaks_faster_than_it_is_heard_is_held_back() {
        let folder = tempfile::tempdir().unwrap();
        let end = folder.path().join("end");
        let mut command = Command::new("/bin/sh");
        command.args(["-c", r#"yes "$(printf %0200d 0)" | head -c 4000000; : > "$0""#]).arg(&end);
        let slow = |_| thread::sleep(Duration::from_millis(5));
        assert_eq!(follow(command, Duration::from_secs(1), &slow), Ended::TooLate);
        assert!(!end.exists(), "everything it said was kept in memory");
    }

    #[test]
    fn a_line_without_an_end_comes_in_pieces() {
        let (ended, lines) = run("head -c 100000 /dev/zero | tr '\\0' x", Duration::from_secs(10));
        assert_eq!((ended, lines.concat().len()), (Ended::Well, 100_000));
        assert!(lines.iter().all(|line| line.len() <= LONGEST_LINE as usize));
    }
}
