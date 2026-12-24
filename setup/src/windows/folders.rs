//! The folders only administrators write in, and those of the player.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result, bail};

use super::{
    access,
    steps::tool,
    win32::{accounts, rights},
};

/// What everybody may read, and administrators alone may write.
const READ_BY_ALL: &str = "(A;OICI;0x1200a9;;;BU)";
/// For hundreds of thousands of files.
const LONG: Duration = Duration::from_secs(1800);

fn list(is_hidden: bool) -> String {
    format!("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA){}", if is_hidden { "" } else { READ_BY_ALL })
}

/// Ours alone from now on, with all that is in it. `is_hidden`: nobody else reads it either.
pub fn protect(folder: &Path, is_hidden: bool) -> Result<()> {
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    if !rights::are_kept_on(&root_of(folder)) {
        bail!("{} is on a drive that keeps no rights: GameCore needs one in NTFS", folder.display());
    }
    let present = rights::access(folder)?;
    let is_good = access::is_for_administrators(&present, &rights::owner(folder)?);
    if is_good && !(is_hidden && present.contains(";;;BU)")) {
        return Ok(());
    }
    rights::set(folder, &format!("O:BA{}", list(is_hidden)))?;
    if fs::read_dir(folder)?.next().is_some() {
        // Who made a file gives itself any right on it, whatever the folder says.
        let inside = folder.join("*");
        let inside = inside.to_string_lossy();
        tool("icacls.exe", &[&inside, "/setowner", "*S-1-5-32-544", "/T", "/C", "/Q"], LONG)?;
        tool("icacls.exe", &[&inside, "/reset", "/T", "/C", "/Q"], LONG)?;
    }
    Ok(())
}

/// The folder of the record. Everybody may add files to `ProgramData`: one that another account made there, and
/// put something in, is not taken over.
pub fn prepare_state(folder: &Path) -> Result<()> {
    if folder.exists() {
        let owner = rights::owner(folder)?;
        let me = accounts::sid_of(&whoami())?;
        let is_ours = access::is_for_administrators("", &owner) || owner == me;
        if !is_ours && fs::read_dir(folder)?.next().is_some() {
            bail!(
                "{} was made by another account ({}): remove it, then install again",
                folder.display(),
                accounts::name_of(&owner).unwrap_or(owner)
            );
        }
    }
    protect(folder, false)?;
    // Whoever may read a file may lock it, and would block every install.
    let lock = folder.join("setup.lock");
    if !lock.exists() {
        fs::File::create(&lock)?;
    }
    rights::set(&lock, "D:PAI(A;;FA;;;SY)(A;;FA;;;BA)")
}

fn whoami() -> String {
    let variable = |name| std::env::var(name).unwrap_or_default();
    format!(r"{}\{}", variable("USERDOMAIN"), variable("USERNAME"))
}

/// The player may change and delete what is in it, now and later.
pub fn give(folder: &Path, player: &str) -> Result<()> {
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let sid = accounts::sid_of(player)?;
    if !rights::are_kept_on(&root_of(folder)) || access::may_modify(&rights::access(folder)?, &sid) {
        return Ok(());
    }
    tool("icacls.exe", &[&folder.to_string_lossy(), "/grant", &format!("*{sid}:(OI)(CI)M"), "/Q"], LONG)?;
    Ok(())
}

/// `C:\` of `C:\GameCore`.
pub fn root_of(folder: &Path) -> String {
    folder.ancestors().last().unwrap_or(folder).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R30
    #[test]
    fn our_folder_is_ours_alone_and_the_lock_is_not_even_read() {
        let place = tempfile::tempdir().unwrap();
        // Without its rights a test that is no administrator could not delete it.
        if !crate::windows::win32::token::is_administrator() {
            return;
        }
        let state = place.path().join("state");
        prepare_state(&state).unwrap();
        prepare_state(&state).unwrap();
        assert!(access::is_for_administrators(
            &rights::access(&state).unwrap(),
            &rights::owner(&state).unwrap()
        ));
        assert!(!rights::access(&state.join("setup.lock")).unwrap().contains(";;;BU)"));
        protect(&state, true).unwrap();
        assert!(!rights::access(&state).unwrap().contains(";;;BU)"));
    }

    // spec 11 R29
    #[test]
    fn the_folder_of_the_games_is_the_players() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("data");
        give(&folder, &whoami()).unwrap();
        let sid = accounts::sid_of(&whoami()).unwrap();
        assert!(access::may_modify(&rights::access(&folder).unwrap(), &sid));
    }
}
