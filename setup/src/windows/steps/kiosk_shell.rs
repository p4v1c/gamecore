//! GameCore as the shell of Windows, in the place of Explorer. The value is the one of the machine: Windows 11
//! Home reads none of the player's (both were measured). `KioskShell` beside it is ours: the session puts the
//! shell back at each start, after a trip to the desktop.

use anyhow::Result;

use super::{plan_back, session_task, sign_in::WINLOGON, take_back, values::to_note};
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
    windows::{
        win32::registry::{self, Data},
        windows_account::Profile,
    },
};

pub const SHELL: &str = "Shell";
pub const OURS: &str = r"HKLM:\SOFTWARE\GameCore";
pub const KIOSK_SHELL: &str = "KioskShell";
pub const EXPLORER: &str = "explorer.exe";
/// Where a GameCore from long ago wrote it, under the player's part of the registry. Windows reads neither.
const LEFTOVERS: [&str; 2] = [
    r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon",
    r"Software\Microsoft\Windows\CurrentVersion\Policies\System",
];

pub struct KioskShell;

fn command(settings: &Settings) -> String {
    format!(r#""{}" shell"#, session_task::session_program(&settings.root).display())
}

/// Of this edition, or the script of the Python one.
pub fn is_ours(shell: &str) -> bool {
    let shell = shell.to_lowercase();
    shell.contains("gamecore-shell") || (shell.contains("gamecore-session.exe") && shell.ends_with(" shell"))
}

pub fn text_of(key: &str, name: &str) -> Result<Option<String>> {
    Ok(registry::read(key, name)?.as_ref().and_then(Data::text).map(str::to_owned))
}

/// What Windows gets back: never nothing, and never a shell that is about to be deleted.
fn former(noted: Option<&str>) -> &str {
    noted.filter(|shell| !shell.is_empty() && !is_ours(shell)).unwrap_or(EXPLORER)
}

impl Step for KioskShell {
    fn name(&self) -> &'static str {
        "set-kiosk-shell"
    }

    fn label(&self) -> &'static str {
        "Console in the place of the desktop"
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn replaces_the_desktop(&self) -> bool {
        true
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !settings.kiosk {
            return Ok(plan_back(self, record));
        }
        let wanted = command(settings);
        let mut changes = Vec::new();
        if !session_task::may_run_session(&settings.player)? {
            changes.push(format!("let {} start the task {}", settings.player, session_task::SESSION));
        }
        if text_of(WINLOGON, SHELL)?.as_ref() != Some(&wanted) || text_of(OURS, KIOSK_SHELL)? != Some(wanted)
        {
            changes.push(
                "start GameCore in the place of the desktop of Windows, which stays one button away"
                    .to_owned(),
            );
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        if !settings.kiosk {
            return take_back(self, record, _say);
        }
        super::need(&session_task::session_program(&settings.root))?;
        session_task::let_run_session(&settings.player)?;
        Profile::of(&settings.player)?.with_settings(remove_leftovers)?;
        let wanted = command(settings);
        for (key, name, noted_as) in [(WINLOGON, SHELL, "MachineShell"), (OURS, KIOSK_SHELL, KIOSK_SHELL)] {
            if text_of(key, name)?.as_ref() != Some(&wanted) {
                record.note(self.name(), noted_as, to_note(registry::read(key, name)?))?;
                registry::write(key, name, &wanted.as_str().into())?;
            }
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        // One that somebody else set since stays.
        if text_of(WINLOGON, SHELL)?.is_none_or(|shell| is_ours(&shell)) {
            let noted = noted.get("MachineShell").and_then(Data::from_json);
            registry::write(WINLOGON, SHELL, &former(noted.as_ref().and_then(Data::text)).into())?;
        }
        registry::delete(OURS, KIOSK_SHELL)?;
        if let Some(player) = record.setting("ConsoleUser")
            && let Ok(profile) = Profile::of(player)
        {
            profile.with_settings(remove_leftovers)?;
        }
        say(Said::Line("Sign out and in again (Ctrl+Alt+Del) to get the desktop of Windows".to_owned()));
        Ok(())
    }
}

fn remove_leftovers(root: &str) -> Result<()> {
    for key in LEFTOVERS.map(|key| format!(r"{root}\{key}")) {
        if text_of(&key, SHELL)?.is_some_and(|shell| is_ours(&shell)) {
            registry::delete(&key, SHELL)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::settings;

    // spec 11 R60
    #[test]
    fn windows_is_never_left_without_a_shell() {
        assert_eq!(former(None), EXPLORER);
        assert_eq!(former(Some("")), EXPLORER);
        assert_eq!(
            former(Some(r#""C:\G\.venv\Scripts\pythonw.exe" "C:\G\install\bin\gamecore-shell""#)),
            EXPLORER
        );
        assert_eq!(former(Some(&command(&settings()))), EXPLORER);
        assert_eq!(former(Some(r"C:\Other\shell.exe")), r"C:\Other\shell.exe");
    }

    // spec 11 R60
    #[test]
    fn the_shell_of_somebody_else_is_not_ours() {
        assert!(!is_ours(EXPLORER));
        assert!(!is_ours(r"C:\Other\shell.exe"));
        assert!(is_ours(&command(&settings())));
    }
}
