//! Copies the player's files out of the program folder of an old install. Asked for by a person, and by
//! nothing else: no update, no start-up, no install step calls it.
//!
//! It copies, and never deletes nor replaces: a copy that turns out wrong costs room on the disk.

use std::path::Path;

use anyhow::{Context, Result, bail};
use platform::files;

use crate::{
    copy::{Copied, copy_missing},
    release::OF_THE_PLAYER,
    system::{Said, Say},
    update::fetch::need_room,
};

/// What there is to copy, or the copy itself with `is_real`. `give`: makes a folder the player's.
pub fn move_data(
    from: &Path,
    to: &Path,
    is_real: bool,
    give: &dyn Fn(&Path) -> Result<()>,
    say: Say,
) -> Result<()> {
    let line = |text: String| say(Said::Line(text));
    if !to.is_absolute() {
        bail!("the new folder must be a full path");
    }
    let from = from.canonicalize().with_context(|| from.display().to_string())?;
    // It may not exist yet, but what it will be made in does.
    let above = to.ancestors().find(|path| path.exists()).context("the new folder is on no disk")?;
    let real_to = above.canonicalize()?.join(to.strip_prefix(above)?);
    if real_to.starts_with(&from) || from.starts_with(&real_to) {
        bail!("{} and {} are one inside the other: choose another folder", from.display(), to.display());
    }

    let mut total = 0;
    for name in OF_THE_PLAYER {
        let folder = from.join(name);
        if files::is_link(&folder) {
            line(format!("{name}: a link, NOT copied. Make it again in {}", to.display()));
            continue;
        }
        if !folder.is_dir() {
            continue;
        }
        let there = look(&folder)?;
        total += there.bytes;
        line(format!("{name}: {} files, {} MB", there.files, there.bytes / 1_000_000));
        for link in there.links {
            line(format!("  {name}/{} is a link, NOT copied: make it again by hand", link.display()));
        }
    }
    if !is_real {
        line(format!("{} MB to copy. Nothing was written. Add --copy to do it.", total / 1_000_000));
        return Ok(());
    }

    need_room(above, total)?;
    for name in OF_THE_PLAYER {
        let folder = from.join(name);
        if files::is_link(&folder) || !folder.is_dir() {
            continue;
        }
        if !to.exists() {
            std::fs::create_dir_all(to).with_context(|| to.display().to_string())?;
            // At once: after a cut nothing says any more that it was made here.
            give(to)?;
        }
        std::fs::create_dir_all(to.join(name)).with_context(|| to.display().to_string())?;
        // Before the copy too: a disk that refuses is told now, not after an hour.
        give(&to.join(name))?;
        let Copied { copied, kept, .. } = copy_missing(&folder, &to.join(name))?;
        give(&to.join(name))?;
        line(format!("{name}: {copied} files copied, {kept} already there and left alone"));
    }
    line(format!("Everything is still in {} too.", from.display()));
    line(format!(
        "GameCore uses the new folder after: gamecore-setup install GAMECORE_DATA={}",
        to.display()
    ));
    line("Look at your library and start a game of each console before you delete the old one.".to_owned());
    Ok(())
}

#[derive(Default)]
struct Found {
    files: u64,
    bytes: u64,
    links: Vec<std::path::PathBuf>,
}

fn look(root: &Path) -> Result<Found> {
    let (mut found, mut folders) = (Found::default(), vec![root.to_owned()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).with_context(|| folder.display().to_string())? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                found.links.push(entry.path().strip_prefix(root)?.to_owned());
            } else if kind.is_dir() {
                folders.push(entry.path());
            } else {
                found.files += 1;
                found.bytes += entry.metadata()?.len();
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    fn old_install() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("GameCore"), folder.path().join("userdata"));
        for (name, content) in
            [("emu/nes/a.nes", "game"), ("config/apps.json", "{}"), ("backend/main.py", "code")]
        {
            let path = from.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        files::link_dir(&from.join("emu/ps2"), folder.path()).unwrap();
        (folder, from, to)
    }

    fn said(from: &Path, to: &Path, is_real: bool) -> Result<String> {
        let lines = std::cell::RefCell::new(String::new());
        let give = |folder: &Path| {
            lines.borrow_mut().push_str(&format!("give {}\n", folder.display()));
            Ok(())
        };
        move_data(from, to, is_real, &give, &|said| *lines.borrow_mut() += &format!("{said:?}\n"))?;
        Ok(lines.into_inner())
    }

    // spec 11 R117
    #[test]
    fn without_being_told_to_it_only_says_what_it_would_copy() {
        let (_folder, from, to) = old_install();
        let said = said(&from, &to, false).unwrap();
        assert!(said.contains("Nothing was written") && said.contains("emu/ps2 is a link"));
        assert!(!to.exists());
    }

    // spec 11 R117
    #[test]
    fn it_copies_the_player_s_files_and_leaves_both_sides_as_they_were() {
        let (_folder, from, to) = old_install();
        fs::create_dir_all(to.join("config")).unwrap();
        fs::write(to.join("config/apps.json"), "mine").unwrap();
        let first = said(&from, &to, true).unwrap();
        // Copied by root: the server could write nothing in them.
        for name in ["emu", "config"] {
            assert!(first.contains(&format!("give {}\n", to.join(name).display())), "{first}");
        }
        assert_eq!(fs::read_to_string(to.join("emu/nes/a.nes")).unwrap(), "game");
        assert_eq!(fs::read_to_string(to.join("config/apps.json")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(from.join("emu/nes/a.nes")).unwrap(), "game");
        assert!(!to.join("emu/ps2").exists() && !to.join("backend").exists());
        assert!(said(&from, &to, true).unwrap().contains("emu: 0 files copied, 1 already there"));
    }

    #[test]
    fn an_account_that_does_not_exist_is_told_before_anything_is_copied() {
        let (_folder, from, to) = old_install();
        let refused = move_data(&from, &to, true, &|_| bail!("no account named smo"), &|_| ());
        assert!(refused.unwrap_err().to_string().contains("smo"));
        assert!(!to.join("emu/nes").exists() && !to.join("config/apps.json").exists());
    }

    /// The run after it finds the folder there, and would leave it to root.
    #[test]
    fn a_copy_that_was_cut_has_given_the_new_folder_already() {
        let (_folder, from, to) = old_install();
        let given = std::cell::RefCell::new(Vec::new());
        let give = |folder: &Path| {
            given.borrow_mut().push(folder.to_owned());
            if folder == to { Ok(()) } else { bail!("cut") }
        };
        assert!(move_data(&from, &to, true, &give, &|_| ()).is_err());
        assert_eq!(given.borrow().first(), Some(&to));
    }

    // spec 11 R117
    #[test]
    fn folders_one_inside_the_other_are_refused() {
        let (folder, from, _) = old_install();
        for to in [from.clone(), from.join("data"), folder.path().to_owned()] {
            assert!(said(&from, &to, true).is_err(), "{}", to.display());
        }
        assert!(!from.join("data").exists());
        // One that was not there is the player's too.
        let made = folder.path().join("made");
        assert!(said(&from, &made, true).unwrap().contains(&format!("give {}\n", made.display())));
    }

    // spec 11 R117
    #[test]
    fn nothing_but_the_command_line_calls_it() {
        let mut folders = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut callers = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if fs::read_to_string(&path).unwrap_or_default().contains("move_data(") {
                    callers.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
        callers.sort();
        assert_eq!(callers, ["cli.rs", "move_data.rs"]);
    }
}
