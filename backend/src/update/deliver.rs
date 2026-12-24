//! Brings the shipped themes to the player's folder. A theme that is not GameCore's is never touched.

use std::{ffi::OsStr, fs, path::Path};

use platform::{crash_point, files};
use serde_json::Value;

use super::check::number;
use crate::foundation::errors::Result;

/// Installs those that are missing, replaces those the release has newer, and gives their names.
///
/// The version before of a replaced one stays in `.prev/<id>`, which no list shows.
pub fn themes(shipped: &Path, installed: &Path) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    if !shipped.is_dir() {
        return Ok(changed);
    }
    fs::create_dir_all(installed)?;
    let mut sources: Vec<_> = fs::read_dir(shipped)?.collect::<std::io::Result<_>>()?;
    sources.sort_by_key(fs::DirEntry::file_name);
    for source in sources.into_iter().filter(|entry| entry.path().is_dir()) {
        let name = source.file_name();
        let target = installed.join(&name);
        // Empty: made by hand, or by a copy that was cut.
        let is_absent = fs::read_dir(&target).map_or(true, |mut files| files.next().is_none());
        if is_absent && !files::is_link(&target) || is_newer(&source.path(), &target) {
            // One theme that cannot be written does not keep the others away.
            match put(&source.path(), installed, &name) {
                Ok(()) => changed.push(name.to_string_lossy().into_owned()),
                Err(error) => log::warn!("theme {} left as it was: {error}", name.display()),
            }
        }
    }
    Ok(changed)
}

/// One already there is the player's.
pub fn missing_file(shipped: &Path, installed: &Path) -> std::io::Result<()> {
    if installed.symlink_metadata().is_ok() {
        return Ok(());
    }
    files::write_atomically(installed, &fs::read(shipped)?)
}

/// Strictly, and only when both say their version: one the player changed so that nobody can read it is his.
fn is_newer(shipped: &Path, present: &Path) -> bool {
    let version = |theme: &Path| {
        let manifest: Value =
            serde_json::from_slice(&files::read_shared(&theme.join("theme.json")).ok()?).ok()?;
        manifest.get("version")?.as_str().filter(|version| !version.is_empty()).map(number)
    };
    matches!((version(shipped), version(present)), (Some(shipped), Some(present)) if shipped > present)
}

/// Written whole beside its place, then renamed: the theme on the screen is never half of one.
fn put(source: &Path, installed: &Path, name: &OsStr) -> std::io::Result<()> {
    let target = installed.join(name);
    let staged = installed.join(format!(".incoming-{}", name.display()));
    remove(&staged)?;
    copy(source, &staged)?;
    crash_point("theme:staged");
    if target.symlink_metadata().is_ok() {
        let kept = installed.join(".prev").join(name);
        remove(&kept)?;
        fs::create_dir_all(installed.join(".prev"))?;
        files::replace_file(&target, &kept)?;
        // A cut here leaves none: the next start finds it missing, and installs it.
        crash_point("theme:taken out");
        return files::replace_file(&staged, &target).inspect_err(|_| {
            let _ = files::replace_file(&kept, &target);
        });
    }
    files::replace_file(&staged, &target)
}

fn remove(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            files::write_atomically(&target, &fs::read(entry.path())?)?;
        }
    }
    Ok(())
}
