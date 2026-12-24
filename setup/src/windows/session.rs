//! `gamecore-session`: what the tasks, the shell of Windows, the shortcuts and the service run. It has no window
//! of its own. ARCHITECTURE §7.

mod application;
mod console;
mod desktop_trip;
mod environment;
mod logs;
mod programs;
mod removal;
mod shell;
mod supervisor;

use std::{fs, process::ExitCode, time::Duration};

use anyhow::Result;

use self::environment::Environment;
use super::{
    state_dir,
    steps::{openssh::OpenSsh, session_task},
    win32::{
        signals::{self, Mutex, Signal},
        tasks,
        token::is_administrator,
    },
};
use crate::{lock::Lock, record::Record};

/// The one supervisor of a sign-in, and how a second one asks it to show the interface.
pub const SESSION_MUTEX: &str = r"Local\GameCoreSession";
const SHOW_EVENT: &str = r"Local\GameCoreSessionShowInterface";
const POLL: Duration = Duration::from_secs(1);

pub fn run(arguments: &[String]) -> ExitCode {
    let done = match arguments.first().map_or("run", String::as_str) {
        "run" => return start(),
        // The way the Python edition had to the desktop.
        "shell" if arguments.get(1).is_some_and(|word| word == "--desktop") => shell::open_desktop_now(),
        "shell" => shell::run(),
        "desktop" => shell::open_desktop_now(),
        "curtain" => super::curtain::serve(),
        "curtain-draw" => super::curtain::draw(),
        "finish-ssh" => finish_ssh(),
        "guard" => super::update::finish_a_cut(),
        "uninstall" => removal::ask(),
        "uninstall-now" => removal::remove(),
        unknown => Err(anyhow::anyhow!("no command named {unknown}")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            note_error(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

/// Nobody sees the output of a program without a window: this note is what the owner finds.
fn note_error(text: &str) {
    log::error!("{text}");
    let _ =
        fs::write(state_dir().join("session-error.log"), format!("{} {text}\n", crate::update::last::now()));
}

fn start() -> ExitCode {
    // The shortcut has no rights and cannot read `session.env`: first ask the copy that runs.
    if let Some(is_told) = tell_the_other(SESSION_MUTEX, SHOW_EVENT) {
        return if is_told { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    // A task asks no question of UAC, which a pad cannot answer.
    if !is_administrator() && tasks::run(session_task::SESSION).unwrap_or(false) {
        return ExitCode::SUCCESS;
    }
    match Environment::read() {
        Err(error) => {
            note_error(&format!("{error:#}. Run the installer again to write it"));
            ExitCode::from(2)
        }
        Ok(environment) => supervise(&environment).unwrap_or_else(|error| {
            note_error(&format!("{error:#}"));
            ExitCode::FAILURE
        }),
    }
}

/// `None`: no other copy runs in this sign-in.
fn tell_the_other(mutex: &str, event: &str) -> Option<bool> {
    signals::is_held(mutex).then(|| signals::send(event))
}

fn supervise(environment: &Environment) -> Result<ExitCode> {
    logs::start(&environment.logs().join("session.log"));
    let Some(_alone) = Mutex::take(SESSION_MUTEX)? else {
        let shown = signals::send(SHOW_EVENT);
        return Ok(if shown { ExitCode::SUCCESS } else { ExitCode::FAILURE });
    };
    let show = Signal::create(SHOW_EVENT)?;
    log::info!("session started ({})", programs::since_the_start_of_the_pc());
    super::win32::screen::no_error_boxes();
    if environment.is_console() {
        console::run(environment, &show)
    } else {
        application::run(environment, &show)
    }
}

/// The task of the start-up, once Windows has put OpenSSH in place.
fn finish_ssh() -> Result<()> {
    let state = state_dir();
    let _lock = Lock::take(&state)?;
    OpenSsh.finish(&mut Record::open(&state)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R61
    #[test]
    fn the_shortcut_wakes_the_copy_that_runs_and_needs_nothing_else() {
        let (mutex, event) = (r"Local\GameCoreTestSession", r"Local\GameCoreTestShow");
        assert_eq!(tell_the_other(mutex, event), None);
        let _running = Mutex::take(mutex).unwrap().unwrap();
        assert_eq!(tell_the_other(mutex, event), Some(false), "it is still starting");
        let show = Signal::create(event).unwrap();
        assert_eq!(tell_the_other(mutex, event), Some(true));
        assert!(show.heard(Duration::ZERO) && !show.heard(Duration::ZERO));
    }
}
