//! Copies files of the player: adds what is missing, and never replaces, deletes or follows a link.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::files;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub copied: u64,
    /// Already there, and left as they are.
    pub kept: u64,
    /// Not copied: where they lead may be outside.
    pub links: Vec<PathBuf>,
}

/// Every file of `from` that `to` does not have.
pub fn copy_missing(from: &Path, to: &Path) -> Result<Copied> {
    let mut done = Copied::default();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let source = from.join(&folder);
        for entry in fs::read_dir(&source).with_context(|| source.display().to_string())? {
            let entry = entry?;
            let inside = folder.join(entry.file_name());
            let target = to.join(&inside);
            let kind = entry.file_type()?;
            if kind.is_symlink() || files::is_link(&entry.path()) {
                done.links.push(inside);
            } else if kind.is_dir() {
                if files::is_link(&target) {
                    // Its place is taken by a door to somewhere else.
                    done.links.push(inside);
                    continue;
                }
                fs::create_dir_all(&target).with_context(|| target.display().to_string())?;
                folders.push(inside);
            } else if !kind.is_file() {
                // A socket or a pipe holds nothing.
            } else if target.symlink_metadata().is_ok() {
                done.kept += 1;
            } else {
                copy_whole(&entry.path(), &target)?;
                done.copied += 1;
            }
        }
    }
    Ok(done)
}

/// Under another name until it is whole: cut in the middle, half a save would be taken for the save.
fn copy_whole(from: &Path, to: &Path) -> Result<()> {
    let mut beside = to.as_os_str().to_owned();
    beside.push(".gamecore-copy");
    let beside = PathBuf::from(beside);
    let copied = fs::copy(from, &beside).and_then(|_| {
        // Read-only files cannot be opened for writing, which Windows asks for a flush.
        if let Ok(file) = File::options().write(true).open(&beside) {
            file.sync_all()?;
        }
        let modified = fs::metadata(from)?.modified()?;
        if let Ok(file) = File::options().write(true).open(&beside) {
            file.set_modified(modified)?;
        }
        files::replace_file(&beside, to)
    });
    if copied.is_err() {
        let _ = fs::remove_file(&beside);
    }
    copied.with_context(|| format!("{} -> {}", from.display(), to.display()))
}
