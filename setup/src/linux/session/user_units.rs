//! The units of the player's account, and which of them belong to an open GameCore.

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use crate::linux::pc::Pc;

pub const TARGET: &str = "gamecore-session.target";
pub const INTERFACE: &str = "gamecore-ui.service";
/// What an account starts by itself, at the sign-in or with a desktop.
const BY_THEMSELVES: [&str; 3] = ["default.target", "timers.target", "graphical-session.target"];

pub struct Units {
    pub pc: Pc,
    /// `~/.config/systemd/user`.
    pub folder: PathBuf,
}

/// Whether a unit an emulator or an addon brought belongs to GameCore.
fn is_ours(units: &Path, name: &str) -> bool {
    match name {
        "embertv.service" | "gamepad-tv-bridge.service" => true,
        // These two also exist without GameCore.
        "azahar-layout-toggle.service" | "melonds-layout-toggle.service" => {
            fs::read_to_string(units.join(name))
                .is_ok_and(|text| text.contains(".local/share/gamecore/layout-toggle/"))
        }
        _ => name.starts_with("gamecore-"),
    }
}

impl Units {
    pub fn of_this_account(pc: &Pc) -> Result<Self> {
        let home = std::env::home_dir().context("this account has no folder")?;
        Ok(Self { pc: pc.clone(), folder: home.join(".config/systemd/user") })
    }

    pub fn tell(&self, words: &[&str]) -> Result<()> {
        self.pc.must("systemctl", &[&["--user"], words].concat()).map(drop)
    }

    /// Also while it is started again after a crash: that is not a GameCore the player closed. Spec 11 R75.
    pub fn interface_is_open(&self) -> bool {
        let asked = self.pc.ask("systemctl", &["--user", "is-active", INTERFACE]);
        asked.is_ok_and(|answer| {
            ["active", "activating", "deactivating", "reloading"].contains(&answer.stdout.trim())
        })
    }

    /// On a desktop: they live while GameCore is open. On a console: from the sign-in on. An addon knows only
    /// the second way, and one may be installed while GameCore runs. Spec 11 R77.
    pub fn belong_to_the_session(&self, is_so: bool) -> Result<()> {
        if move_links(&self.folder, is_so)? { self.tell(&["daemon-reload"]) } else { Ok(()) }
    }

    /// Those that live while GameCore is open.
    pub fn of_the_session(&self) -> Result<Vec<String>> {
        let links = links(&self.folder.join(format!("{TARGET}.wants")))?;
        Ok(links.iter().filter_map(|link| Some(link.file_name()?.to_str()?.to_owned())).collect())
    }
}

fn move_links(units: &Path, to_session: bool) -> Result<bool> {
    let wants = |target: &str| units.join(format!("{target}.wants"));
    let from: Vec<&str> = if to_session { BY_THEMSELVES.to_vec() } else { vec![TARGET] };
    let to = wants(if to_session { TARGET } else { "default.target" });
    let mut is_moved = false;
    for target in from {
        for link in links(&wants(target))? {
            let Some(name) = link.file_name().and_then(OsStr::to_str) else { continue };
            // That of the interface is of the edition before: the target wants it by itself.
            if name == INTERFACE || !is_ours(units, name) {
                continue;
            }
            fs::create_dir_all(&to)?;
            fs::rename(&link, to.join(name)).with_context(|| link.display().to_string())?;
            is_moved = true;
        }
    }
    Ok(is_moved)
}

fn links(folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        entries => entries.with_context(|| folder.display().to_string())?,
    };
    Ok(entries.flatten().map(|entry| entry.path()).collect())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    // spec 11 R77
    #[test]
    fn what_an_addon_starts_at_the_sign_in_waits_for_gamecore_on_a_desktop() {
        let home = tempfile::tempdir().unwrap();
        let units = home.path();
        let toggle = "ExecStart=%h/.local/share/gamecore/layout-toggle/run";
        for (name, text) in [
            ("gamecore-x.service", ""),
            ("melonds-layout-toggle.service", toggle),
            ("azahar-layout-toggle.service", ""),
        ] {
            fs::write(units.join(name), text).unwrap();
        }
        fs::create_dir(units.join("default.target.wants")).unwrap();
        for name in [
            "gamecore-x.service",
            "melonds-layout-toggle.service",
            "azahar-layout-toggle.service",
            "mine.service",
            "embertv.service",
            INTERFACE,
        ] {
            symlink(units.join(name), units.join("default.target.wants").join(name)).unwrap();
        }
        let names = |target: &str| {
            let mut names: Vec<_> = links(&units.join(format!("{target}.wants")))
                .unwrap()
                .iter()
                .map(|link| link.file_name().unwrap().to_str().unwrap().to_owned())
                .collect();
            names.sort();
            names
        };
        assert!(move_links(units, true).unwrap());
        assert_eq!(names(TARGET), ["embertv.service", "gamecore-x.service", "melonds-layout-toggle.service"]);
        assert_eq!(names("default.target"), ["azahar-layout-toggle.service", INTERFACE, "mine.service"]);
        assert!(!move_links(units, true).unwrap());
        assert!(move_links(units, false).unwrap());
        assert!(names(TARGET).is_empty() && names("default.target").len() == 6);
    }
}
