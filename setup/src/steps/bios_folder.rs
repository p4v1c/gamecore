//! The folder of BIOS, firmware and key files somebody chose, copied into `<data>/bios`, where the server
//! files them at its next start. The originals stay, and so does a file already there.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use platform::files;

use crate::{
    copy::copy_missing,
    record::Record,
    settings::{Settings, is_inside},
    system::{Said, Say, Step, SystemSetup},
};

/// A games library chosen by mistake must not fill the disk.
const MAX_BYTES: u64 = 8_000_000_000;

pub struct BiosFolder {
    pub system: Arc<dyn SystemSetup>,
}

impl Step for BiosFolder {
    fn name(&self) -> &'static str {
        "bios-folder"
    }

    fn label(&self) -> &'static str {
        "BIOS files"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let Some(source) = &settings.bios_source else { return Ok(vec![]) };
        Ok(vec![format!(
            "copy the BIOS files of {} to {}",
            source.display(),
            settings.data.join("bios").display()
        )])
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, say: Say) -> Result<()> {
        let Some(source) = &settings.bios_source else { return Ok(()) };
        let to = settings.data.join("bios");
        take(source, &to, MAX_BYTES, say).with_context(|| {
            format!(
                "nothing taken from {}. You can copy the files into {} at any time",
                source.display(),
                to.display()
            )
        })?;
        self.system.give_to_player(settings, &to)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

fn take(source: &Path, to: &Path, max_bytes: u64, say: Say) -> Result<()> {
    if !source.is_dir() {
        bail!(
            "it cannot be found. An administrator does not see a network drive by its letter: copy the folder to this PC"
        );
    }
    if source.parent().is_none() {
        bail!("it is a whole disk");
    }
    let (real_source, real_to) = (source.canonicalize()?, real(to));
    if real_source == real_to {
        return Ok(());
    }
    let os = if cfg!(windows) { platform::Os::Windows } else { platform::Os::Linux };
    if is_inside(os, &real_to, &real_source) || is_inside(os, &real_source, &real_to) {
        bail!("it holds GameCore's own files");
    }
    // This runs as an administrator, and the player may write where it goes.
    if files::is_link(to) {
        bail!("{} is a link to another folder", to.display());
    }
    if is_over(source, max_bytes)? {
        bail!(
            "it holds more than {} GB, more than BIOS and firmware files ever take",
            max_bytes / 1_000_000_000
        );
    }
    fs::create_dir_all(to)?;
    let done = copy_missing(source, to)?;
    say(Said::Line(format!("{} files copied, {} already there", done.copied, done.kept)));
    Ok(())
}

/// Of a folder that may not exist yet.
fn real(path: &Path) -> PathBuf {
    let found = path.ancestors().find_map(|there| {
        let rest = path.strip_prefix(there).ok()?;
        Some(there.canonicalize().ok()?.join(rest))
    });
    found.unwrap_or_else(|| path.to_owned())
}

/// Stops at the limit. Links are not followed.
fn is_over(folder: &Path, limit: u64) -> Result<bool> {
    let (mut total, mut folders) = (0_u64, vec![folder.to_owned()]);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).with_context(|| folder.display().to_string())? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(entry.metadata()?.len());
            }
            if total > limit {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R46
    #[test]
    fn the_originals_stay_and_so_does_a_file_already_there() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("data/bios"));
        fs::create_dir_all(from.join("ps2")).unwrap();
        fs::create_dir_all(&to).unwrap();
        fs::write(from.join("ps2/a.bin"), "new").unwrap();
        fs::write(from.join("b.bin"), "new").unwrap();
        fs::write(to.join("b.bin"), "mine").unwrap();
        take(&from, &to, 100, &|_| {}).unwrap();
        assert_eq!(fs::read_to_string(to.join("ps2/a.bin")).unwrap(), "new");
        assert_eq!(fs::read_to_string(to.join("b.bin")).unwrap(), "mine");
        assert!(from.join("ps2/a.bin").exists());
    }

    // spec 11 R46
    #[test]
    fn a_wrong_folder_is_refused_and_copies_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (data, games) = (folder.path().join("data"), folder.path().join("games"));
        let to = data.join("bios");
        fs::create_dir_all(&games).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(games.join("game.iso"), vec![0; 200]).unwrap();
        for (source, says) in [
            (games.as_path(), "more than"),
            (data.as_path(), "GameCore's own"),
            (Path::new("/"), "a whole disk"),
            (&folder.path().join("none"), "cannot be found"),
        ] {
            let refusal = take(source, &to, 100, &|_| {}).unwrap_err().to_string();
            assert!(refusal.contains(says), "{refusal}");
        }
        // The same folder by another way, and `bios` is not in it yet.
        let door = folder.path().join("door");
        files::link_dir(&door, &data).unwrap();
        assert!(take(&data, &door.join("bios"), 100, &|_| {}).unwrap_err().to_string().contains("own files"));
        assert!(!to.exists());
        files::link_dir(&to, &games).unwrap();
        fs::write(games.join("game.iso"), "").unwrap();
        let bios = folder.path().join("bios");
        fs::create_dir(&bios).unwrap();
        assert!(take(&bios, &to, 100, &|_| {}).unwrap_err().to_string().contains("a link"));
    }
}
