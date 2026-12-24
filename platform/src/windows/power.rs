//! Windows: its own `shutdown.exe`; the account of the console holds the right.

use std::{env, os::windows::process::CommandExt, process::Command, time::Duration};

use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::{Error, Power, Result, ask};

const LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct WindowsPower;

impl Power for WindowsPower {
    fn shut_down(&self, force: bool) -> Result<()> {
        shutdown("/s", force)
    }

    fn restart(&self, force: bool) -> Result<()> {
        shutdown("/r", force)
    }

    fn is_desktop_apart(&self) -> bool {
        false
    }

    /// The session of GameCore runs on under the desktop. A second one wakes it and ends: what the shortcut does.
    fn leave_desktop(&self) -> Result<()> {
        let session = env::current_exe()?.with_file_name("gamecore-session.exe");
        let answer = ask(&mut Command::new(session), LIMIT)?;
        if answer.is_success() { Ok(()) } else { Err(Error::other(answer.complaint())) }
    }
}

/// `force`: without it a program with something to save stops everything behind a question no pad answers.
fn shutdown(what: &str, force: bool) -> Result<()> {
    let mut command = Command::new("shutdown.exe");
    command.arg(what).args(force.then_some("/f")).args(["/t", "0"]).creation_flags(CREATE_NO_WINDOW.0);
    let answer = ask(&mut command, LIMIT)?;
    if answer.is_success() { Ok(()) } else { Err(Error::other(answer.complaint())) }
}
