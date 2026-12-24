//! The service that keeps the screen black around a session: "Please wait", the picture of the account,
//! "Welcome", "Restarting". Only where nobody has to sign in and the console is the shell: anywhere else those
//! screens are for a person. What it does is in `curtain.rs`.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};

use super::{session_task::session_program, sign_in};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Say, Step},
    windows::{
        folders,
        win32::services::{self, New, Start},
    },
};

pub const SERVICE: &str = "GameCoreCurtain";
const STOP_LIMIT: Duration = Duration::from_secs(20);

pub struct Curtain;

/// Outside the program folder, which an update replaces while this runs.
fn folder() -> PathBuf {
    let programs = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    Path::new(&programs).join("GameCore Curtain")
}

fn program() -> PathBuf {
    folder().join("gamecore-session.exe")
}

fn is_there(root: &Path) -> Result<bool> {
    let same = || -> std::io::Result<bool> { Ok(fs::read(session_program(root))? == fs::read(program())?) };
    Ok(services::exists(SERVICE)? && same().unwrap_or(false))
}

fn has_something() -> Result<bool> {
    Ok(services::exists(SERVICE)? || folder().exists())
}

fn is_asked(settings: &Settings) -> bool {
    settings.mode == Mode::Console && settings.signs_in && settings.kiosk && settings.quiet_boot
}

fn remove() -> Result<()> {
    if services::exists(SERVICE)? {
        services::stop(SERVICE, STOP_LIMIT)?;
        services::delete(SERVICE)?;
    }
    let folder = folder();
    let gone = crate::server::wait(STOP_LIMIT, || !folder.exists() || fs::remove_dir_all(&folder).is_ok());
    if gone { Ok(()) } else { fs::remove_dir_all(&folder).with_context(|| folder.display().to_string()) }
}

impl Step for Curtain {
    fn name(&self) -> &'static str {
        "install-curtain"
    }

    fn label(&self) -> &'static str {
        "Black screen around the sessions"
    }

    fn is_core(&self) -> bool {
        false
    }

    /// The Python edition noted nothing.
    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some() || (!record.is_empty() && has_something().unwrap_or(false))
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(match is_asked(settings) {
            true if !is_there(&settings.root)? => {
                vec![
                    "keep the screen black while Windows starts and stops (the service GameCoreCurtain)"
                        .to_owned(),
                ]
            }
            false if has_something()? => vec![format!("remove the service {SERVICE}")],
            _ => vec![],
        })
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, _say: Say) -> Result<()> {
        if is_asked(settings) {
            super::need(&session_program(&settings.root))?;
        }
        // What is, and not what was asked: a curtain over a password box shuts everybody out.
        if !(is_asked(settings) && sign_in::is_effective(settings)) {
            return remove();
        }
        if is_there(&settings.root)? {
            return Ok(());
        }
        remove()?;
        folders::protect(&folder(), false)?;
        let program = program();
        fs::copy(session_program(&settings.root), &program).with_context(|| program.display().to_string())?;
        services::create(&New {
            name: SERVICE,
            shown: "GameCore Curtain",
            description: "Keeps the screen black while Windows starts and stops",
            command: &format!(r#""{}" curtain"#, program.display()),
            start: Start::Automatic,
            // With the first ones, or "Please wait" shows for a second before it.
            group: "COM Infrastructure",
        })?;
        services::restart_after_a_crash(SERVICE, Some(Duration::from_secs(1)))?;
        services::start(SERVICE).map(drop)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        remove()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::settings;

    // spec 11 R64
    #[test]
    fn no_curtain_where_a_person_has_to_sign_in() {
        assert!(is_asked(&settings()));
        let mut asks = settings();
        asks.signs_in = false;
        assert!(!is_asked(&asks));
        let mut desktop = settings();
        desktop.kiosk = false;
        assert!(!is_asked(&desktop));
        let mut application = settings();
        application.mode = Mode::Application;
        assert!(!is_asked(&application));
    }
}
