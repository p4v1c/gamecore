//! The account of the player: its settings, its folders, its name for Windows.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::win32::{
    accounts,
    registry::{self, Hive},
};

const PROFILES: &str = r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

pub fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// `DOMAIN\name`. The record holds a bare name for an account of this PC.
pub fn qualified(player: &str) -> String {
    if player.contains('\\') { player.to_owned() } else { format!(r"{}\{player}", computer()) }
}

/// Who sits at the PC: not the administrator who answered the question of UAC.
pub fn player() -> Option<String> {
    let (domain, name) = accounts::at_the_screen()?;
    let is_here = domain.is_empty() || domain.eq_ignore_ascii_case(&computer());
    Some(if is_here { name } else { format!(r"{domain}\{name}") })
}

pub struct Profile {
    pub sid: String,
    pub folder: PathBuf,
}

impl Profile {
    pub fn of(player: &str) -> Result<Self> {
        let sid = accounts::sid_of(&qualified(player))?;
        let folder = registry::read(&format!(r"{PROFILES}\{sid}"), "ProfileImagePath")?;
        let folder = folder.as_ref().and_then(|folder| folder.text()).map(|text| expand(text, None));
        let folder = folder.with_context(|| format!("{player} never signed in on this PC"))?;
        Ok(Self { sid, folder: folder.into() })
    }

    /// Where the player's Documents are: OneDrive may have moved them. `None`: nobody is signed in there.
    pub fn documents(&self) -> Option<PathBuf> {
        let key = format!(
            r"HKU\{}\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
            self.sid
        );
        let moved = registry::read(&key, "Personal").ok().flatten();
        let moved = moved.as_ref().and_then(|path| path.text());
        Some(
            moved.map_or_else(
                || self.folder.join("Documents"),
                |path| expand(path, Some(&self.folder)).into(),
            ),
        )
    }

    /// Calls `action` with the player's own part of the registry, opened for that when nobody is signed in there.
    /// Never `HKCU`: the installer may run in the account of another administrator.
    pub fn with_settings<T>(&self, action: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        const NAME: &str = "GameCoreSetup";
        let open = format!(r"HKU\{}", self.sid);
        if registry::has_key(&open)? {
            return action(&open);
        }
        let _hive = Hive::load(&self.folder.join("NTUSER.DAT"), NAME)?;
        action(&format!(r"HKU\{NAME}"))
    }
}

/// The names between `%`, of this program's environment; `%USERPROFILE%` is the player's, not ours.
fn expand(text: &str, profile: Option<&Path>) -> String {
    let mut parts = text.split('%');
    let mut whole = parts.next().unwrap_or_default().to_owned();
    while let Some(name) = parts.next() {
        let rest = parts.next().unwrap_or_default();
        match profile.filter(|_| name.eq_ignore_ascii_case("USERPROFILE")) {
            Some(profile) => whole += &profile.to_string_lossy(),
            None => whole += &std::env::var(name).unwrap_or_else(|_| format!("%{name}%")),
        }
        whole += rest;
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_the_player_are_not_those_of_who_installs() {
        let profile = Path::new(r"C:\Users\Player");
        assert_eq!(expand(r"%USERPROFILE%\Documents", Some(profile)), r"C:\Users\Player\Documents");
        assert_eq!(expand(r"D:\Mine", Some(profile)), r"D:\Mine");
        assert_eq!(expand("%NOBODY_SETS_THIS%x", None), "%NOBODY_SETS_THIS%x");
    }

    #[test]
    fn an_account_of_this_pc_is_named_with_the_pc() {
        assert_eq!(qualified(r"OFFICE\player"), r"OFFICE\player");
        assert_eq!(qualified("player"), format!(r"{}\player", computer()));
    }
}
