//! Puts a program in `emulators/<folder>`, updates it, takes it away.
//!
//! Only files an archive brought are ever replaced or deleted: the receipt of the last install names them.
//! Everything else in the folder (saves, settings, firmware, shader caches) is the player's and is never
//! moved, not even for a moment: the games inside RPCS3 can weigh hundreds of gigabytes.
//!
//! What is not finished stays in the dot folders, on the same disk, so that every move is a rename. The
//! folders, the receipts and the journal are those of the present Windows edition.

use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use jiff::ZonedDateTime;
use platform::{crash_point, files};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    archive::{allow_writing, clear, files_of, safe_path},
    glob::Glob,
};
use crate::foundation::{Error, errors::Result};

const STAGING: &str = ".staging";
const DOWNLOADS: &str = ".downloads";
/// `<name>/journal.json` and `<name>/files/`: what an install under way has taken out.
const PREVIOUS: &str = ".prev";
const RECEIPTS: &str = ".receipts";
const JOURNAL: &str = "journal.json";
const LOCK: &str = ".lock";
/// A program we start on another thread holds our files too, for the instant before it becomes itself.
const LOCK_TRIES: u32 = 10;
const LOCK_WAIT: Duration = Duration::from_millis(50);

/// What the last install of a part was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Receipt {
    pub schema: u32,
    pub dir: String,
    pub version: String,
    /// Changes when upstream publishes another file.
    pub source_id: String,
    pub url: String,
    pub installed_at: String,
    /// Relative to `dir`, with `/`.
    pub files: Vec<String>,
}

/// What the archive that is put in place is.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub version: String,
    pub source_id: String,
    pub url: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    dir: String,
    /// The one before, as it was. Empty: there was none.
    receipt: Value,
    moved: Vec<String>,
    added: Vec<String>,
}

/// `emulators/`, held by one install at a time: also the one of another program, such as `gamecore emu`.
pub struct Store {
    root: PathBuf,
    /// Let go by the system when this program dies.
    _lock: File,
}

impl Store {
    /// Undoes what an interrupted install left, or throws it away.
    pub fn open(root: &Path) -> Result<Self> {
        // Not the folders above it: with the player's disk unplugged, that would install on the system's.
        if !root.is_dir() {
            fs::create_dir(root)
                .map_err(|error| Error::conflict(format!("{} cannot be made: {error}", root.display())))?;
        }
        // Only its existence and its lock matter: nothing is written in it.
        let lock = File::options().append(true).create(true).open(root.join(LOCK))?;
        let mut tries = LOCK_TRIES;
        while let Err(refused) = lock.try_lock() {
            match refused {
                TryLockError::WouldBlock if tries > 0 => thread::sleep(LOCK_WAIT),
                TryLockError::WouldBlock => return Err(Error::conflict("another install is running")),
                TryLockError::Error(error) => return Err(error.into()),
            }
            tries -= 1;
        }
        let store = Self { root: root.to_owned(), _lock: lock };
        store.recover()?;
        store.clear_unfinished();
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn downloads(&self) -> PathBuf {
        self.root.join(DOWNLOADS)
    }

    pub fn staging(&self, name: &str) -> PathBuf {
        self.root.join(STAGING).join(name)
    }

    /// Puts back the old version of what a crash or a power cut caught half replaced.
    fn recover(&self) -> Result<()> {
        for name in folders_in(&self.root.join(PREVIOUS)) {
            let folder = self.root.join(PREVIOUS).join(&name);
            if folder.join(JOURNAL).is_file() {
                self.undo(&name).map_err(|error| {
                    let why = error.words();
                    Error::conflict(format!("an interrupted install of {name} could not be undone: {why}"))
                })?;
                log::info!("emulators: the interrupted install of {name} is undone");
            }
            clear(&folder);
        }
        Ok(())
    }

    /// May be cut itself, and run again from its start.
    fn undo(&self, name: &str) -> Result<()> {
        let folder = self.root.join(PREVIOUS).join(name);
        let journal: Journal = serde_json::from_slice(&files::read_shared(&folder.join(JOURNAL))?)?;
        let dest = self.root.join(safe_path(&journal.dir)?);
        // They did not exist before: never the player's.
        for path in &journal.added {
            delete(&dest.join(safe_path(path)?))?;
        }
        for path in &journal.moved {
            let path = safe_path(path)?;
            let saved = folder.join("files").join(&path);
            if saved.is_file() {
                rename(&saved, &dest.join(&path))?;
                crash_point("undo:moved back");
            }
        }
        prune(&dest, &journal.added);
        let receipt = receipt_file(&self.root, name);
        if journal.receipt.as_object().is_none_or(Map::is_empty) {
            delete(&receipt)?;
        } else {
            write_json(&receipt, &journal.receipt)?;
        }
        crash_point("undo:receipt");
        fs::remove_file(folder.join(JOURNAL))?;
        Ok(())
    }

    /// Moves the files of `staged` into `dir`: all of them, or none.
    ///
    /// A file of the player's with the name of a new one wins, and so does one that matches `keep`. The bytes
    /// of `staged` are on the disk itself: `archive::unpack` sees to it.
    pub fn commit(
        &self,
        name: &str,
        staged: &Path,
        dir: &str,
        origin: Origin,
        keep: &[String],
    ) -> Result<()> {
        let dest = self.place(dir)?;
        let before = read_receipt_text(&self.root, name)?;
        let receipt: Option<Receipt> = before.clone().and_then(|text| serde_json::from_value(text).ok());
        let changes = Changes::between(&dest, staged, receipt.as_ref(), keep)?;
        refuse_running(&dest, &changes.taken_out)?;

        let previous = self.root.join(PREVIOUS).join(name);
        let journal = Journal {
            dir: dir.to_owned(),
            receipt: before.unwrap_or_else(|| Value::Object(Map::new())),
            moved: changes.taken_out.clone(),
            added: changes.added.clone(),
        };
        let after = Receipt {
            schema: 1,
            dir: dir.to_owned(),
            version: origin.version,
            source_id: origin.source_id,
            url: origin.url,
            installed_at: ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
            files: changes.ours.clone(),
        };
        write_json(&previous.join(JOURNAL), &journal)?;
        crash_point("install:journal");
        if let Err(error) = self.replace(&dest, staged, &previous, &changes, name, &after) {
            self.recover()?;
            let why = error.words();
            return Err(Error::conflict(format!("the new version could not be put in place: {why}")));
        }
        // From here on it is the new version.
        fs::remove_file(previous.join(JOURNAL))?;
        crash_point("install:done");
        clear(&previous);
        clear(staged);
        Ok(())
    }

    fn replace(
        &self,
        dest: &Path,
        staged: &Path,
        previous: &Path,
        changes: &Changes,
        name: &str,
        after: &Receipt,
    ) -> Result<()> {
        for (count, path) in changes.taken_out.iter().enumerate() {
            rename(&dest.join(path), &previous.join("files").join(path))?;
            crash_point(&format!("install:out {count}"));
        }
        prune(dest, &changes.taken_out);
        for (count, path) in changes.put.iter().enumerate() {
            rename(&staged.join(path), &dest.join(path))?;
            crash_point(&format!("install:in {count}"));
        }
        write_json(&receipt_file(&self.root, name), after)?;
        crash_point("install:receipt");
        Ok(())
    }

    /// Deletes the program, never a file of the player's. Gives how many files went.
    ///
    /// Cut halfway, it leaves the receipt: the next install puts back what is gone, the next removal ends it.
    pub fn remove(&self, name: &str, dir: &str) -> Result<usize> {
        let dest = self.place(dir)?;
        let receipt = read_receipt(&self.root, name)?.unwrap_or_default();
        let paths = receipt.files.iter().map(|path| safe_path(path)).collect::<Result<Vec<_>>>()?;
        let there: Vec<String> = paths.iter().filter(|path| dest.join(path).is_file()).cloned().collect();
        refuse_running(&dest, &there)?;
        for (count, path) in there.iter().enumerate() {
            delete(&dest.join(path))
                .map_err(|error| Error::conflict(format!("it could not be deleted: {error}")))?;
            crash_point(&format!("remove:file {count}"));
        }
        prune(&dest, &paths);
        if !files::is_link(&dest) {
            // Refused when saves or settings are left in it.
            let _ = fs::remove_dir(&dest);
        }
        delete(&receipt_file(&self.root, name))?;
        Ok(there.len())
    }

    /// The Flatpak ids of a pack that had none of them: whichever is there later came with GameCore, and its
    /// uninstaller may take it away.
    pub fn remember_app(&self, app_ids: &[String]) -> Result<()> {
        write_json(&app_file(&self.root, app_ids), &json!({"schema": 1, "app_ids": app_ids}))
    }

    pub fn forget_app(&self, app_ids: &[String]) -> Result<()> {
        Ok(delete(&app_file(&self.root, app_ids))?)
    }

    /// The folder a pack names, once its links are followed: a pack does not write outside `emulators/`.
    fn place(&self, dir: &str) -> Result<PathBuf> {
        let dest = self.root.join(safe_path(dir)?);
        let root = self.root.canonicalize()?;
        let found = dest.ancestors().find_map(|folder| folder.canonicalize().ok());
        if dir.starts_with('.') || !found.is_some_and(|folder| folder.starts_with(&root)) {
            return Err(Error::conflict(format!("{dir} is not a folder of the emulators")));
        }
        Ok(dest)
    }

    fn clear_unfinished(&self) {
        clear(&self.root.join(STAGING));
        clear(&self.root.join(DOWNLOADS));
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.clear_unfinished();
    }
}

/// Whether an install was cut, and its remains wait.
pub fn is_unfinished(root: &Path) -> bool {
    [STAGING, DOWNLOADS, PREVIOUS].iter().any(|name| !folders_in(&root.join(name)).is_empty())
}

/// # Errors
/// The receipt is there and cannot be read: without it a file of the player's would pass for one of ours.
pub fn read_receipt(root: &Path, name: &str) -> Result<Option<Receipt>> {
    Ok(read_receipt_text(root, name)?.and_then(|text| serde_json::from_value(text).ok()))
}

/// A broken one is none: installing again is the only cure, and must stay possible with a pad.
fn read_receipt_text(root: &Path, name: &str) -> Result<Option<Value>> {
    match files::read_shared(&receipt_file(root, name)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok().filter(Value::is_object)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::conflict(format!("the record of {name} could not be read: {error}"))),
    }
}

fn receipt_file(root: &Path, name: &str) -> PathBuf {
    root.join(RECEIPTS).join(format!("{name}.json"))
}

/// Packs that share an emulator have the same ids.
fn app_file(root: &Path, app_ids: &[String]) -> PathBuf {
    receipt_file(root, &format!("flatpak.{}", app_ids.first().map_or("", String::as_str)))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(files::write_atomically(path, &serde_json::to_vec_pretty(value)?)?)
}

/// Every path is relative to the program's folder, with `/`.
#[derive(Debug, Default)]
struct Changes {
    /// Files of the last version, replaced or gone upstream.
    taken_out: Vec<String>,
    /// All that comes from the archive.
    put: Vec<String>,
    /// Those of `put` that had nothing in their place.
    added: Vec<String>,
    /// For the receipt.
    ours: Vec<String>,
}

impl Changes {
    fn between(dest: &Path, staged: &Path, receipt: Option<&Receipt>, keep: &[String]) -> Result<Self> {
        let keep: Vec<Glob> = keep.iter().map(|pattern| Glob::any_case(pattern)).collect();
        let is_kept = |path: &str| keep.iter().any(|pattern| pattern.matches(path));
        // The disk says whether `Lib/x.dll` and `lib/x.dll` are one file: on Windows they are.
        let real = |path: &str| dest.join(path).canonicalize().ok();

        let old = receipt.map_or(&[][..], |receipt| &receipt.files);
        let old = old.iter().map(|path| safe_path(path)).collect::<Result<Vec<_>>>()?;
        let old_files: HashSet<PathBuf> = old.iter().filter_map(|path| real(path)).collect();
        let mut changes = Self::default();
        let mut new_files = HashSet::new();
        for file in files_of(staged) {
            let path = relative(&file, staged)?;
            let Some(present) = real(&path) else {
                changes.added.push(path.clone());
                changes.put.push(path);
                continue;
            };
            let was_ours = old_files.contains(&present);
            new_files.insert(present);
            // Without a receipt the folder was filled by hand: the names of the archive are ours.
            if is_kept(&path) || (receipt.is_some() && !was_ours) {
                if was_ours {
                    changes.ours.push(path);
                }
                continue;
            }
            // Moved away as a file is, all that the player has in it would go with the old version.
            if dest.join(&path).is_dir() {
                return Err(Error::conflict(format!("there is a folder where the file {path} goes")));
            }
            changes.taken_out.push(path.clone());
            changes.put.push(path);
        }
        for path in old {
            let is_gone = real(&path).is_some_and(|file| !new_files.contains(&file));
            if is_gone && !is_kept(&path) && dest.join(&path).is_file() {
                changes.taken_out.push(path);
            }
        }
        changes.ours.extend_from_slice(&changes.put);
        changes.ours.sort();
        Ok(changes)
    }
}

fn relative(file: &Path, folder: &Path) -> Result<String> {
    let path = file.strip_prefix(folder)?.to_str().map(|path| path.replace('\\', "/"));
    path.ok_or_else(|| Error::conflict("the archive holds a name that is not text"))
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    if to.exists() {
        allow_writing(to)?;
    }
    files::replace_file(from, to)
}

fn delete(file: &Path) -> io::Result<()> {
    let _ = allow_writing(file);
    match fs::remove_file(file) {
        // The second when the player has a file where its folder would be.
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            Ok(())
        }
        answer => answer,
    }
}

/// Deletes the folders these files left empty. Looks into no other one.
fn prune(dest: &Path, paths: &[String]) {
    let mut folders = BTreeSet::new();
    for path in paths {
        folders.extend(Path::new(path).ancestors().skip(1).filter(|folder| !folder.as_os_str().is_empty()));
    }
    // The deepest first: a folder sorts before what is in it.
    for folder in folders.iter().rev() {
        let folder = dest.join(folder);
        // A folder the player moved to another disk stays linked.
        if !files::is_link(&folder) {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Windows renames the files of a running program without a word, but opens none for writing. Linux renames
/// them too, and there the program goes on with the old ones.
fn refuse_running(dest: &Path, paths: &[String]) -> Result<()> {
    for path in paths {
        let name = path.to_lowercase();
        let file = dest.join(path);
        let is_program = name.ends_with(".exe") || name.ends_with(".dll");
        if !is_program || fs::metadata(&file).is_ok_and(|found| found.permissions().readonly()) {
            continue;
        }
        if File::options().read(true).write(true).open(&file).is_err() {
            return Err(Error::conflict("it is running: close it first"));
        }
    }
    Ok(())
}

fn folders_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.file_name().into_string().ok()).collect()
}

#[cfg(test)]
mod tests;
