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
    let (lines, heard) = mpsc::channel();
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
            let last = Instant::now() + LAST_WORDS;
            while let Ok(line) = heard.recv_timeout(last.saturating_duration_since(Instant::now())) {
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
fn read(pipe: Option<impl Read + Send + 'static>, lines: mpsc::Sender<String>) {
    thread::spawn(move || {
        let Some(pipe) = pipe else { return };
        for line in BufReader::new(pipe).split(b'\n').map_while(std::io::Result::ok) {
            if lines.send(String::from_utf8_lossy(&line).trim_end().to_owned()).is_err() {
                return;
            }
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
}
