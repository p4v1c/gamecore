//! What "Uninstall" in the settings of Windows runs. `gamecore-setup uninstall` never asks; this does, once, and
//! says how it ended.

use std::{fs, os::windows::process::CommandExt, path::Path};

use anyhow::{Context, Result, bail};

use super::desktop_trip::{Real, open_the_desktop};
use crate::{
    command::command,
    lock::Lock,
    windows::{
        folders, running, state_dir,
        win32::shell::{asks_yes, delete_at_next_start, run_as_administrator, tell},
    },
};

const CREATE_NEW_CONSOLE: u32 = 0x10;
const QUESTION: &str = "Remove GameCore from this PC?\n\nWindows gets its own settings back. Your games, saves and settings stay.";

pub fn ask() -> Result<()> {
    if asks_yes(QUESTION) {
        run_as_administrator(&std::env::current_exe()?, "uninstall-now")?;
    }
    Ok(())
}

/// With every right. Windows deletes no program that runs, so what does the work is a copy, out of the folder
/// that goes.
pub fn remove() -> Result<()> {
    let folder = state_dir().join("uninstall");
    let own = std::env::current_exe()?;
    if own.parent() != Some(&folder) {
        let source = own.parent().context("this program has no folder")?;
        if let Err(error) = copy(source, &folder) {
            tell(
                "GameCore was not removed. Restart the PC, then uninstall it again from the settings of Windows.",
            );
            return Err(error);
        }
        command(&folder.join("gamecore-session.exe"))?.arg("uninstall-now").current_dir(&folder).spawn()?;
        return Ok(());
    }
    // Its console shows each step: it takes a minute.
    let mut uninstall = command(&folder.join("gamecore-setup.exe"))?;
    let done = uninstall.arg("uninstall").current_dir(&folder).creation_flags(CREATE_NEW_CONSOLE).status()?;
    for name in ["gamecore-setup.exe", "gamecore-session.exe", ""] {
        let _ = delete_at_next_start(&folder.join(name));
    }
    if !done.success() {
        tell("GameCore was not removed completely. Uninstall it again from the settings of Windows.");
        bail!("the uninstall ended with {done}");
    }
    if let Err(error) = open_the_desktop(&Real) {
        log::warn!("no desktop: {error:#}");
    }
    tell("GameCore was removed. Restart the PC to finish. Your games, saves and settings are still there.");
    Ok(())
}

fn copy(source: &Path, folder: &Path) -> Result<()> {
    // Empty, and ours alone: what is in it runs with every right.
    if folder.exists() {
        // The last words of an uninstall from before stay on the screen until somebody closes them, and Windows
        // keeps a program that runs. One still at work holds the lock.
        drop(Lock::take(&state_dir())?);
        running::end_all(folder)?;
        fs::remove_dir_all(folder).with_context(|| folder.display().to_string())?;
    }
    folders::protect(folder, true)?;
    for name in ["gamecore-setup.exe", "gamecore-session.exe"] {
        fs::copy(source.join(name), folder.join(name)).with_context(|| name.to_owned())?;
    }
    Ok(())
}
