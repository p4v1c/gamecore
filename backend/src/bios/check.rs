//! Which system files each console has, and whether they are the right ones. Read only.
//!
//! A missing BIOS gives no message a player can act on: the emulator stays on a black screen. Absent and
//! wrong are told apart, because "copy this file" is the wrong answer to a damaged one. Only a file that is
//! required and absent refuses a launch: a regional dump the pack does not list works all the same.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use md5::{Digest, Md5};
use platform::Places;
use serde::Serialize;

use crate::{
    App,
    foundation::PackId,
    packs::{AnyBios, Bios, BiosFile, Firmware, Install, Pack},
};

/// The worst is the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Mismatch,
    Absent,
}

/// One console of `GET /bios`.
#[derive(Debug, Clone, Serialize)]
pub struct Console {
    pub id: PackId,
    pub label: String,
    pub platform: String,
    pub color: String,
    pub dir: String,
    /// Of its worst required file.
    pub status: Status,
    pub files: Vec<Entry>,
    /// Whether its tile is on the grid.
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Empty: any file of the folder.
    pub file: String,
    pub path: String,
    pub required: bool,
    pub note: String,
    pub expected_md5: String,
    /// Of a wrong file: support can answer without asking for it.
    pub actual_md5: String,
    /// Whether its content was compared.
    pub verified: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub any_file: bool,
    pub status: Status,
}

/// Hashes read once. The size and the time are in the key: the verdict follows a file that was replaced.
#[derive(Default)]
pub struct Hashes(Mutex<HashMap<(PathBuf, u64, SystemTime), String>>);

impl Hashes {
    fn of(&self, path: &Path) -> io::Result<String> {
        let metadata = fs::metadata(path)?;
        let key = (path.to_owned(), metadata.len(), metadata.modified()?);
        let lock = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = lock().get(&key) {
            return Ok(known.clone());
        }
        let hash = md5_of(path)?;
        lock().insert(key, hash.clone());
        Ok(hash)
    }
}

pub fn md5_of(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Md5::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
        }
        hash.update(buffer.get(..count).unwrap_or_default());
    }
}

/// Where a pack's system files go on this PC. `None`: it has none.
pub fn folder_of(app: &App, pack: &Pack) -> Option<PathBuf> {
    let bios = pack.bios.as_ref()?;
    // The program of the system wins over the Flatpak when it is there, and has its own folder.
    let native = pack.launch.as_ref().and_then(|launch| launch.prefer_if_present.as_ref());
    let is_native =
        native.is_some_and(|it| app.machine.programs.is_launcher_there(&expand(app, pack, &it.path)));
    let written = bios.native_dir.as_ref().filter(|_| is_native).unwrap_or(&bios.dir);
    Some(expand(app, pack, written).into())
}

pub fn firmware_folder(app: &App, pack: &Pack) -> Option<PathBuf> {
    let firmware = pack.bios.as_ref()?.firmware.as_ref()?;
    Some(expand(app, pack, &firmware.dir).into())
}

fn expand(app: &App, pack: &Pack, text: &str) -> String {
    let roots = app.paths.roots();
    let app_ids = match &pack.install {
        Some(Install::Flatpak { app_ids }) => app_ids.clone(),
        _ => Vec::new(),
    };
    let places =
        Places { root: roots.root.clone(), data: roots.data.clone(), home: roots.home.clone(), app_ids };
    app.machine.programs.expand(text, &places)
}

/// The consoles that need system files, in the order of the grid.
pub fn report(app: &App, packs: &[Arc<Pack>], is_on_the_grid: &dyn Fn(&PackId) -> bool) -> Vec<Console> {
    let mut packs: Vec<&Arc<Pack>> = packs.iter().filter(|pack| pack.bios.is_some()).collect();
    packs.sort_by_key(|pack| (pack.order.unwrap_or(10_000), pack.id.clone()));
    let console = |pack: &Arc<Pack>| {
        let (folder, files) = entries(app, pack, true)?;
        let required = files.iter().filter(|file| file.required);
        Some(Console {
            id: pack.id.clone(),
            label: pack.label.clone(),
            platform: pack.platform.clone(),
            color: pack.color.clone(),
            dir: folder.display().to_string(),
            status: required.map(|file| file.status).max().unwrap_or(Status::Ok),
            files,
            installed: is_on_the_grid(&pack.id),
        })
    };
    packs.into_iter().filter_map(console).collect()
}

/// The sentence shown instead of starting an emulator that would stay on a black screen. Reads no file: a
/// launch does not wait for a hash.
pub fn missing_sentence(app: &App, pack: &Pack) -> Option<String> {
    let (_, files) = entries(app, pack, false)?;
    let missing: Vec<String> = files
        .iter()
        .filter(|file| file.required && file.status == Status::Absent)
        .map(|file| {
            let place = if file.any_file {
                format!("there is no BIOS in {}", file.path)
            } else {
                format!("{} is missing. It belongs at {}", file.file, file.path)
            };
            format!("{place}. {}", file.note)
        })
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "{} cannot start: {} Copy your file into {}: GameCore puts it in its place.",
            pack.label,
            missing.join(" "),
            app.paths.bios().display()
        )
    })
}

fn entries(app: &App, pack: &Pack, with_hashes: bool) -> Option<(PathBuf, Vec<Entry>)> {
    let bios: &Bios = pack.bios.as_ref()?;
    let folder = folder_of(app, pack)?;
    let hashes = with_hashes.then_some(&app.bios.hashes);
    let mut files: Vec<Entry> = bios.files.iter().map(|file| file_entry(file, &folder, hashes)).collect();
    files.extend(bios.any_file.as_ref().map(|any| any_entry(any, &folder)));
    if let (Some(firmware), Some(folder)) = (&bios.firmware, firmware_folder(app, pack)) {
        files.push(firmware_entry(firmware, &folder));
    }
    Some((folder, files))
}

fn entry(file: &str, path: &Path, required: bool, note: &str, is_there: bool) -> Entry {
    Entry {
        file: file.to_owned(),
        path: path.display().to_string(),
        required,
        note: note.to_owned(),
        expected_md5: String::new(),
        actual_md5: String::new(),
        verified: false,
        any_file: false,
        status: if is_there { Status::Ok } else { Status::Absent },
    }
}

fn file_entry(wanted: &BiosFile, folder: &Path, hashes: Option<&Hashes>) -> Entry {
    let path = folder.join(&wanted.file);
    let is_there = path.is_file();
    let mut entry = entry(&wanted.file, &path, wanted.required, &wanted.note, is_there);
    entry.expected_md5 = wanted.md5.join(" or ");
    let Some(hashes) = hashes.filter(|_| is_there && !wanted.md5.is_empty()) else { return entry };
    match hashes.of(&path) {
        Ok(actual) => {
            entry.verified = true;
            if !wanted.md5.contains(&actual) {
                entry.status = Status::Mismatch;
                entry.actual_md5 = actual;
            }
        }
        // Not called wrong: its owner would replace a good dump.
        Err(error) => log::warn!("bios: {} cannot be read: {error}", path.display()),
    }
    entry
}

/// DuckStation takes any image it recognises, at the top of one folder. `min_size` keeps the emulator's own
/// small files from passing for one.
fn any_entry(wanted: &AnyBios, folder: &Path) -> Entry {
    let is_one = |entry: io::Result<fs::DirEntry>| {
        entry
            .and_then(|entry| fs::metadata(entry.path()))
            .is_ok_and(|file| file.is_file() && file.len() >= wanted.min_size.unwrap_or(0))
    };
    let is_there = fs::read_dir(folder).is_ok_and(|mut files| files.any(is_one));
    Entry { any_file: true, ..entry("", folder, wanted.required, &wanted.note, is_there) }
}

fn firmware_entry(wanted: &Firmware, folder: &Path) -> Entry {
    let is_there = fs::read_dir(folder).is_ok_and(|mut files| files.next().is_some());
    entry(&wanted.label, folder, wanted.required, &wanted.note, is_there)
}

#[cfg(test)]
mod tests;
