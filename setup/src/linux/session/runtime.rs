//! `<XDG_RUNTIME_DIR>/gamecore/`: the notes the session, the interface and the server leave each other. The
//! folder goes when the account signs out.

use std::{
    env,
    fs::{self, DirBuilder, File},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::files::write_private_atomically;

use crate::{
    command::command,
    environment::plain_line,
    linux::{
        pc::Pc,
        written::{remove, write},
    },
    update::last::now,
};

/// Written by the interface when the player picks the desktop.
pub const LEAVE: &str = "leave-to-desktop";
/// GameCore switched the Bluetooth of this PC on.
pub const BLUETOOTH: &str = "bluetooth-started";
/// GameCore is being closed.
pub const CLOSING: &str = "app-closing";
/// While it is there, the server knows which screen is GameCore's.
const SESSION: &str = "session.env";
/// Root is replacing GameCore, by the process whose number is in it.
const AT_WORK: &str = "/run/gamecore/at-work";

/// To the journal: `journalctl -t gamecore-session`. SDDM keeps nothing of what a session prints.
pub fn log(text: &str) {
    eprintln!("gamecore-session: {text}");
    let told = command(Path::new("/usr/bin/logger"))
        .and_then(|mut logger| Ok(logger.args(["-t", "gamecore-session", "--", text]).status()?));
    if let Err(error) = told {
        eprintln!("gamecore-session: the journal was not told: {error:#}");
    }
}

pub struct Runtime(PathBuf);

impl Runtime {
    pub fn open() -> Result<Self> {
        let own = || PathBuf::from(format!("/run/user/{}", rustix::process::getuid().as_raw()));
        Self::at(&env::var_os("XDG_RUNTIME_DIR").map_or_else(own, PathBuf::from))
    }

    pub fn at(parent: &Path) -> Result<Self> {
        let folder = parent.join("gamecore");
        let made = match DirBuilder::new().mode(0o700).create(&folder) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))
            }
            made => made,
        };
        made.with_context(|| folder.display().to_string())?;
        Ok(Self(folder))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn has(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    pub fn put(&self, name: &str) -> Result<()> {
        File::create(self.path(name)).map(drop).with_context(|| name.to_owned())
    }

    /// `true`: it was there.
    pub fn take(&self, name: &str) -> bool {
        fs::remove_file(self.path(name)).is_ok()
    }

    /// Which screen is GameCore's. The time makes two sessions on one screen differ.
    pub fn declare(&self, display: &str, cookie: Option<&str>, desktop: Option<&str>) -> Result<()> {
        let started = now();
        let lines = [
            ("DISPLAY", Some(display)),
            ("XAUTHORITY", cookie),
            ("XDG_SESSION_DESKTOP", desktop),
            ("STARTED", Some(&started)),
        ];
        let mut text = String::new();
        for (name, value) in lines {
            if let Some(value) = value {
                text.push_str(&plain_line(name, value)?);
                text.push('\n');
            }
        }
        write_private_atomically(&self.path(SESSION), text.as_bytes()).context(SESSION)
    }

    pub fn withdraw(&self) {
        self.take(SESSION);
    }
}

/// An install or an update runs: an interface that is not there is not one the player closed.
pub fn root_is_at_work() -> bool {
    fs::read_to_string(AT_WORK).is_ok_and(|text| is_alive(text.trim()))
}

/// A power cut leaves nothing in `/run`. A program that died leaves the number of nobody.
fn is_alive(number: &str) -> bool {
    !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && fs::read_to_string(format!("/proc/{number}/comm"))
            .is_ok_and(|name| name.trim_end().starts_with("gamecore-setup"))
}

/// Tells the sessions that GameCore is being replaced, for as long as this process lives.
pub fn root_begins(pc: &Pc, is_on: bool) -> Result<()> {
    let path = pc.file(AT_WORK);
    if is_on {
        write(&path, std::process::id().to_string().as_bytes(), 0o644)
    } else {
        remove(&path).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_told_the_screen_and_nobody_else_may_read_it() {
        let parent = tempfile::tempdir().unwrap();
        let runtime = Runtime::at(parent.path()).unwrap();
        runtime.declare(":0", Some("/run/user/1000/cookie"), Some("gamecore")).unwrap();
        let file = runtime.path(SESSION);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(
            "DISPLAY=:0\nXAUTHORITY=/run/user/1000/cookie\nXDG_SESSION_DESKTOP=gamecore\nSTARTED="
        ));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(runtime.declare(":0\nEVIL=1", None, None).is_err());
        runtime.withdraw();
        assert!(!file.exists());
        runtime.put(LEAVE).unwrap();
        assert!(Runtime::at(parent.path()).unwrap().take(LEAVE) && !runtime.has(LEAVE));
    }

    // spec 11 R75
    #[test]
    fn a_dead_update_does_not_hold_the_session() {
        for number in ["", "x", "../1", "4194999", "1"] {
            assert!(!is_alive(number), "{number}");
        }
    }
}
