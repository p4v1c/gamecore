//! The copy left beside a file of the player, or of an emulator, before GameCore changes it for the first
//! time. Uninstalling gives it back.

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::files;

use crate::foundation::errors::Result;

/// `<file>.<suffix>`.
pub(super) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

/// Never touches a copy that is there: only the first one is the original. It has the rights of the original,
/// which may hold a key, and is never open to more people in between.
pub(super) fn keep_first(path: &Path, suffix: &str, original: &[u8]) -> Result<()> {
    let copy = beside(path, suffix);
    if copy.symlink_metadata().is_err() {
        files::write_private_atomically(&copy, original)?;
        fs::set_permissions(&copy, fs::metadata(path)?.permissions())?;
    }
    Ok(())
}
