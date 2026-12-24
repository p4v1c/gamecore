//! Runs a program of the system for its answer, and ends it when it takes too long.

use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Result};

const LOOK_EVERY: Duration = Duration::from_millis(5);
/// For what a program that has ended left in its pipe.
const LAST_WORDS: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// `None`: ended by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Answer {
    pub fn is_success(&self) -> bool {
        self.code == Some(0)
    }

    /// Why it failed, in its own words.
    pub fn complaint(&self) -> String {
        let words =
            [&self.stderr, &self.stdout].into_iter().map(|text| text.trim()).find(|text| !text.is_empty());
        words.map_or_else(|| format!("ended with {:?}", self.code), str::to_owned)
    }
}

/// `Unavailable`: there is no such program. The program gets no input.
pub fn ask(command: &mut Command, limit: Duration) -> Result<Answer> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Error::Unavailable,
        io::ErrorKind::PermissionDenied => Error::Denied,
        _ => Error::other(error.to_string()),
    })?;
    let stdout = collect(child.stdout.take());
    let stderr = collect(child.stderr.take());
    let code = wait(&mut child, limit)?;
    let text = |words: mpsc::Receiver<String>| words.recv_timeout(LAST_WORDS).unwrap_or_default();
    Ok(Answer { code, stdout: text(stdout), stderr: text(stderr) })
}

/// Reads on a thread: a program that fills one pipe while nobody reads it never ends. A grandchild may hold
/// the pipe open for ever, so the thread is not joined.
fn collect(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (words, answer) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = words.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    answer
}

fn wait(child: &mut Child, limit: Duration) -> Result<Option<i32>> {
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) if Instant::now() < end => thread::sleep(LOOK_EVERY),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::TimedOut);
            }
            Err(error) => return Err(Error::other(error.to_string())),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn shell(script: &str, limit: Duration) -> Result<Answer> {
        ask(Command::new("/bin/sh").args(["-c", script]), limit)
    }

    #[test]
    fn a_program_answers_with_its_words_and_its_code() {
        let answer = shell("echo out; echo err >&2; exit 3", Duration::from_secs(5)).unwrap();
        assert_eq!((answer.code, answer.stdout.as_str()), (Some(3), "out\n"));
        assert_eq!(answer.complaint(), "err");
    }

    #[test]
    fn one_that_hangs_is_ended() {
        let start = Instant::now();
        assert_eq!(shell("exec sleep 30", Duration::from_millis(50)), Err(Error::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_missing_program_is_unavailable() {
        assert_eq!(ask(&mut Command::new("/no/such/program"), LAST_WORDS), Err(Error::Unavailable));
    }
}
