//! A folder of saves no option names: it is put aside, and a link to the folder of who plays takes its place.
//! A rename where it is, never a copy: the saves themselves are not touched. Spec 04 §1.5 "dirs".

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::{crash_point, files};

use crate::foundation::errors::Result;

/// Of the first profile's own folder, while another one plays. The name is on the players' disks.
const ASIDE: &str = ".gamecore-primary";

fn aside(folder: &Path) -> PathBuf {
    let mut name = folder.file_name().unwrap_or_default().to_owned();
    name.push(ASIDE);
    folder.with_file_name(name)
}

fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// A link made here leads into the folder of the profiles. Any other one is the owner's: his saves are on
/// another disk.
fn is_ours(folder: &Path, root: &Path) -> bool {
    files::is_link(folder) && files::link_target(folder).is_ok_and(|target| target.starts_with(root))
}

fn both_exist(folder: &Path, aside: &Path) -> anyhow::Error {
    // The emulator put a real folder over the link: nobody can tell whose saves those are.
    anyhow::anyhow!("{} and {} both exist: sort them out by hand", folder.display(), aside.display())
}

/// Makes `folder` lead to `target`, both created when missing.
pub fn place(folder: &Path, target: &Path, root: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    if let Some(parent) = folder.parent() {
        // This may be the first start of the emulator, which makes it.
        fs::create_dir_all(parent)?;
    }
    if is_ours(folder, root) {
        // Of a game of the same profile, suspended: its emulator still writes through it.
        if files::link_target(folder)? == target {
            return Ok(());
        }
        files::unlink_dir(folder)?;
        crash_point("saves:link removed");
    } else if is_there(folder) {
        let aside = aside(folder);
        if is_there(&aside) {
            return Err(both_exist(folder, &aside).into());
        }
        files::replace_file(folder, &aside)?;
        crash_point("saves:folder put aside");
    }
    files::link_dir(folder, target)?;
    crash_point("saves:folder linked");
    Ok(())
}

/// Gives the emulator its own folder back. Nothing when it has it.
pub fn give_back(folder: &Path, root: &Path) -> Result<()> {
    let aside = aside(folder);
    if is_ours(folder, root) {
        files::unlink_dir(folder)?;
        crash_point("saves:link removed");
    } else if is_there(folder) {
        return if is_there(&aside) { Err(both_exist(folder, &aside).into()) } else { Ok(()) };
    }
    if is_there(&aside) {
        files::replace_file(&aside, folder)?;
        crash_point("saves:folder back");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    struct Disk {
        _folder: TempDir,
        root: PathBuf,
        saves: PathBuf,
        sam: PathBuf,
    }

    fn disk() -> Disk {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile-saves");
        let sam = root.join("b2/ppsspp/SAVEDATA");
        Disk { root, sam, saves: folder.path().join("PSP/SAVEDATA"), _folder: folder }
    }

    fn write(folder: &Path, name: &str, text: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(name), text).unwrap();
    }

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    // spec 04 R37
    #[test]
    fn a_folder_is_swapped_for_a_link_and_renamed_back() {
        let Disk { root, saves, sam, .. } = &disk();
        write(saves, "own", "owner");
        place(saves, sam, root).unwrap();
        write(saves, "new", "sam");
        assert_eq!(read(sam, "new").as_deref(), Some("sam"));
        assert_eq!(read(saves, "own"), None);
        for _ in 0..2 {
            give_back(saves, root).unwrap();
            assert!(!files::is_link(saves));
            assert_eq!(read(saves, "own").as_deref(), Some("owner"));
            assert_eq!(read(saves, "new"), None);
        }
        assert_eq!(read(sam, "new").as_deref(), Some("sam"), "his save stays his");
    }

    // spec 04 R37
    #[test]
    fn a_second_profile_may_be_the_first_to_play() {
        let Disk { root, saves, sam, .. } = &disk();
        place(saves, sam, root).unwrap();
        assert!(files::is_link(saves));
        place(saves, &root.join("c3/ppsspp/SAVEDATA"), root).unwrap();
        give_back(saves, root).unwrap();
        assert!(!is_there(saves) && saves.parent().unwrap().is_dir());
    }

    // spec 04 R37
    #[test]
    fn two_real_folders_are_never_merged() {
        let Disk { root, saves, sam, .. } = &disk();
        write(saves, "own", "one");
        write(&aside(saves), "own", "two");
        assert!(give_back(saves, root).is_err());
        assert!(place(saves, sam, root).is_err());
        assert_eq!(read(saves, "own").as_deref(), Some("one"));
        assert_eq!(read(&aside(saves), "own").as_deref(), Some("two"));
    }

    // spec 04 R37
    #[test]
    fn a_link_the_owner_made_is_his_folder() {
        let Disk { root, saves, sam, .. } = &disk();
        let elsewhere = root.with_file_name("usb");
        write(&elsewhere, "own", "owner");
        fs::create_dir_all(saves.parent().unwrap()).unwrap();
        files::link_dir(saves, &elsewhere).unwrap();
        give_back(saves, root).unwrap();
        assert_eq!(read(saves, "own").as_deref(), Some("owner"));
        place(saves, sam, root).unwrap();
        assert_eq!(read(saves, "own"), None);
        give_back(saves, root).unwrap();
        assert!(files::is_link(saves));
        assert_eq!(read(saves, "own").as_deref(), Some("owner"));
    }
}
