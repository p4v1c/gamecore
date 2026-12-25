//! The player's own settings that keep Windows off the screen, and at the uninstall the folders our windows left
//! in the profile. Always in the player's part of the registry: the installer may run as somebody else.

use std::{fs, path::Path};

use anyhow::{Context, Result};
use serde_json::{Map, Value};

use super::values::to_note;
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Say, Step},
    windows::{
        win32::{accounts, registry},
        windows_account::{Profile, qualified},
    },
};

struct Own {
    key: &'static str,
    name: &'static str,
    value: u32,
    is_of_a_console: bool,
}

const VALUES: [Own; 3] = [
    // "Let's finish setting up your device", over the whole screen.
    Own {
        key: r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
        name: "ScoobeSystemSettingEnabled",
        value: 0,
        is_of_a_console: true,
    },
    // The Guide button is GameCore's, and not of the Game Bar.
    Own {
        key: r"Software\Microsoft\GameBar",
        name: "UseNexusForGameBarEnabled",
        value: 0,
        is_of_a_console: false,
    },
    // No password after a sleep on a PC with Modern Standby, which does not read the power plan. This number
    // means never.
    Own { key: r"Control Panel\Desktop", name: "DelayLockInterval", value: u32::MAX, is_of_a_console: true },
];

/// What our windows write there: browser profiles with their sign-ins, caches, logs. Then up to 2 GB of films
/// that Stremio kept.
const FOLDERS: [&str; 11] = [
    r"AppData\Roaming\gamecore-electron",
    r"AppData\Roaming\gamecore-browser",
    r"AppData\Roaming\gamecore-portal",
    r"AppData\Roaming\gamecore-discord",
    r"AppData\Roaming\gamecore-youtube",
    r"AppData\Roaming\gamecore-twitch",
    r"AppData\Roaming\gamecore-wizard",
    r"AppData\Roaming\gamecore-setup",
    r"AppData\Roaming\GameCore",
    r"AppData\Local\GameCore",
    r"AppData\Local\Stremio\stremio-cache",
];

impl Own {
    fn noted_as(&self) -> String {
        format!(r"{}\{}", self.key, self.name)
    }

    fn is_wanted(&self, settings: &Settings) -> bool {
        !self.is_of_a_console || settings.mode == Mode::Console
    }

    fn is_set(&self, root: &str) -> Result<bool> {
        let present = registry::read(&format!(r"{root}\{}", self.key), self.name)?;
        Ok(present.and_then(|data| data.number()) == Some(self.value))
    }
}

pub struct UserProfile;

impl UserProfile {
    fn set(&self, root: &str, settings: &Settings, record: &mut Record) -> Result<()> {
        for own in &VALUES {
            let key = format!(r"{root}\{}", own.key);
            if own.is_wanted(settings) {
                if !own.is_set(root)? {
                    record.note(self.name(), &own.noted_as(), to_note(registry::read(&key, own.name)?))?;
                    registry::write(&key, own.name, &own.value.into())?;
                }
            } else if let Some(before) = noted_value(record, own) {
                registry::put_back(&key, own.name, &before)?;
                record.forget(self.name(), &own.noted_as())?;
            }
        }
        Ok(())
    }
}

fn noted_value(record: &Record, own: &Own) -> Option<Value> {
    record.step("set-user-profile")?.get(&own.noted_as()).cloned()
}

fn put_back(root: &str, noted: &Map<String, Value>) -> Result<()> {
    for own in &VALUES {
        if let Some(before) = noted.get(&own.noted_as()) {
            registry::put_back(&format!(r"{root}\{}", own.key), own.name, before)?;
        }
    }
    Ok(())
}

fn remove_folders(profile: &Path) -> Result<()> {
    for name in FOLDERS {
        let folder = profile.join(name);
        // The player may have put a link in its place: what it shows is not ours.
        if platform::files::is_link(&folder) {
            continue;
        }
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).with_context(|| folder.display().to_string());
            }
            _ => {}
        }
    }
    Ok(())
}

impl Step for UserProfile {
    fn name(&self) -> &'static str {
        "set-user-profile"
    }

    fn label(&self) -> &'static str {
        "Settings of the player's account"
    }

    fn is_core(&self) -> bool {
        false
    }

    /// The folders are there whatever was noted.
    fn is_recorded(&self, record: &Record) -> bool {
        !record.is_empty()
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let profile = Profile::of(&settings.player)?;
        let found = profile.with_settings(|root| {
            let mut changes = Vec::new();
            for own in &VALUES {
                if !own.is_wanted(settings) {
                    if noted_value(record, own).is_some() {
                        changes.push(format!("put {} back for {}", own.name, settings.player));
                    }
                } else if !own.is_set(root)? {
                    changes.push(format!("set {} = {} for {}", own.name, own.value, settings.player));
                }
            }
            Ok(changes)
        });
        super::unless_refused(found, vec![])
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        Profile::of(&settings.player)?.with_settings(|root| self.set(root, settings, record))
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let player = record.setting("ConsoleUser").context("the record does not say who plays")?;
        if accounts::sid_of(&qualified(player)).is_err() {
            say(Said::Line(format!("the account {player} is gone, and its settings with it")));
            return Ok(());
        }
        let profile = Profile::of(player)?;
        remove_folders(&profile.folder)?;
        match super::noted(record, self.name()) {
            Some(noted) => profile.with_settings(|root| put_back(root, noted)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::{record_of, settings};

    // spec 11 R45
    #[test]
    fn the_values_go_in_the_part_of_the_registry_that_is_given() {
        let root = r"HKCU:\Software\GameCoreTest\profile";
        registry::delete_key(root).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let mut record = record_of(folder.path(), "{}");
        let mut settings = settings();
        UserProfile.set(root, &settings, &mut record).unwrap();
        assert!(VALUES.iter().all(|own| own.is_set(root).unwrap()));
        // The PC is no console any more: only the Guide button stays ours.
        settings.mode = Mode::Application;
        UserProfile.set(root, &settings, &mut record).unwrap();
        assert_eq!(
            VALUES.iter().map(|own| own.is_set(root).unwrap()).collect::<Vec<_>>(),
            [false, true, false]
        );
        put_back(root, record.step(UserProfile.name()).unwrap()).unwrap();
        assert!(VALUES.iter().all(|own| !own.is_set(root).unwrap()));
        registry::delete_key(root).unwrap();
    }

    // spec 11 R105
    #[test]
    fn our_folders_go_and_nothing_else_of_the_profile() {
        let profile = tempfile::tempdir().unwrap();
        let kept = [
            r"AppData\Roaming\gamecore-notes.txt",
            r"AppData\Roaming\Mozilla\profile.ini",
            r"AppData\Local\Stremio\stremio-server\settings.json",
            r"Documents\GameCore\roms\game.iso",
        ];
        let gone = [r"AppData\Roaming\gamecore-browser\Cookies", r"AppData\Local\Stremio\stremio-cache\film"];
        for path in kept.iter().chain(&gone).map(|path| profile.path().join(path)) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        remove_folders(profile.path()).unwrap();
        assert!(kept.iter().all(|path| profile.path().join(path).is_file()));
        assert!(gone.iter().all(|path| !profile.path().join(path).exists()));
    }
}
