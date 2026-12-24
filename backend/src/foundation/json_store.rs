//! One settings file of the player, kept in memory. Spec 01 §3.3; architecture §8.
//!
//! A file that is not the expected JSON is never treated as an empty one: the first write puts it aside
//! before replacing it. One that cannot even be read may be good: nothing is written over it, and it is tried
//! again at the next call. A write that fails changes nothing in memory.
//!
//! Every call may touch the disk: call it on a worker.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

use platform::{crash_point, files};
use serde::{Serialize, de::DeserializeOwned};

use super::errors::{Error, Result};

/// What a settings file gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded<T> {
    Missing,
    Good(T),
    /// The reason, for the log or for a page that names the file.
    Unreadable(String),
}

/// Date and size: enough to notice a change made by a person or another program.
type Stamp = Option<(SystemTime, u64)>;

struct State<T> {
    value: Arc<T>,
    /// Of the file as it was last read or written. The outer `None`: never read, or not this time.
    stamp: Option<Stamp>,
    problem: Option<String>,
}

pub struct JsonStore<T> {
    path: PathBuf,
    /// Brings every value into its range: after a read and before a write.
    repair: fn(&mut T),
    write: fn(&Path, &[u8]) -> io::Result<()>,
    state: Mutex<State<T>>,
}

impl<T: Serialize + DeserializeOwned + Default + Clone> JsonStore<T> {
    /// Nothing is read yet. Keep unknown keys of the file with a `#[serde(flatten)]` map in `T`.
    pub fn new(path: PathBuf, repair: fn(&mut T)) -> Self {
        let state = State { value: Arc::default(), stamp: None, problem: None };
        Self { path, repair, write: files::write_atomically, state: Mutex::new(state) }
    }

    /// The same for a file that holds a secret: only this account can read it.
    pub fn new_private(path: PathBuf, repair: fn(&mut T)) -> Self {
        Self { write: files::write_private_atomically, ..Self::new(path, repair) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The present value. For an unreadable file, the last good one, or the defaults.
    pub fn read(&self) -> Arc<T> {
        self.fresh().value.clone()
    }

    /// The same, for a caller that must tell a missing file from a broken one.
    pub fn load(&self) -> Loaded<Arc<T>> {
        let state = self.fresh();
        match &state.problem {
            Some(problem) => Loaded::Unreadable(problem.clone()),
            None if state.stamp == Some(None) => Loaded::Missing,
            None => Loaded::Good(state.value.clone()),
        }
    }

    /// Changes a copy, writes it, then publishes it. An error of `change` or of the disk changes nothing.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        let mut state = self.fresh();
        if let (None, Some(problem)) = (&state.stamp, &state.problem) {
            return Err(self.fault(problem));
        }
        let mut value = T::clone(&state.value);
        let answer = change(&mut value)?;
        (self.repair)(&mut value);
        let mut bytes = serde_json::to_vec_pretty(&value)?;
        bytes.push(b'\n');

        if state.problem.is_some() {
            self.put_aside()?;
        }
        crash_point("store:before write");
        (self.write)(&self.path, &bytes).map_err(|error| self.fault(&error))?;
        state.stamp = Some(stamp(&self.path).map_err(|error| self.fault(&error))?);
        state.value = Arc::new(value);
        state.problem = None;
        Ok(answer)
    }

    fn fault(&self, error: &dyn std::fmt::Display) -> Error {
        Error::Failed(anyhow::anyhow!("{}: {error}", self.path.display()))
    }

    /// The state, read again when the file is another than the one seen last.
    fn fresh(&self) -> MutexGuard<'_, State<T>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let found = match stamp(&self.path) {
            Ok(found) if state.stamp == Some(found) => return state,
            Ok(found) => found,
            Err(error) => {
                state.stamp = None;
                self.note_problem(&mut state, error.to_string());
                return state;
            }
        };
        if found.is_none() {
            state.stamp = Some(found);
            (state.value, state.problem) = (Arc::default(), None);
            return state;
        }
        let bytes = match files::read_shared(&self.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                // Without a stamp: it may be readable the next time with the same date and size.
                state.stamp = None;
                self.note_problem(&mut state, error.to_string());
                return state;
            }
        };
        state.stamp = Some(found);
        match parse::<T>(&bytes) {
            Ok(mut value) => {
                (self.repair)(&mut value);
                (state.value, state.problem) = (Arc::new(value), None);
            }
            Err(problem) => self.note_problem(&mut state, problem),
        }
        state
    }

    fn note_problem(&self, state: &mut State<T>, problem: String) {
        if state.problem.as_ref() != Some(&problem) {
            log::warn!("{}: {problem}", self.path.display());
        }
        state.problem = Some(problem);
    }

    /// Keeps the bad file beside, as `<name>.broken-<date>`. A failure refuses the write.
    fn put_aside(&self) -> Result<()> {
        let now = jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S%.3f");
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".broken-{now}"));
        let bad = files::read_shared(&self.path).map_err(|error| self.fault(&error))?;
        if parse::<T>(&bad).is_ok() {
            return Err(self.fault(&"written by another program at this very moment"));
        }
        // It may hold a secret, and nobody else needs it.
        files::write_private_atomically(&self.path.with_file_name(name), &bad)
            .map_err(|error| self.fault(&error))?;
        crash_point("store:put aside");
        Ok(())
    }
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> std::result::Result<T, String> {
    // Notepad writes this mark in front of UTF-8.
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(text).map_err(|error| format!("not the expected JSON: {error}"))
}

/// `Ok(None)`: no file. A folder that is gone too is an unplugged disk, which is an error and not an empty box.
fn stamp(path: &Path) -> io::Result<Stamp> {
    match fs::metadata(path) {
        Ok(found) => Ok(Some((found.modified()?, found.len()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::metadata(path.parent().unwrap_or(Path::new(".")))?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde::Deserialize;
    use serde_json::{Map, Value};

    use super::*;

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Standby {
        minutes: u32,
        #[serde(flatten)]
        others: Map<String, Value>,
    }

    fn store(folder: &Path) -> JsonStore<Standby> {
        JsonStore::new(folder.join("standby.json"), |standby: &mut Standby| {
            standby.minutes = standby.minutes.min(60)
        })
    }

    fn set(store: &JsonStore<Standby>, minutes: u32) -> Result<()> {
        store.change(|standby| {
            standby.minutes = minutes;
            Ok(())
        })
    }

    fn aside(folder: &Path) -> Vec<PathBuf> {
        let files = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
        files.filter(|path| path.to_string_lossy().contains(".broken-")).collect()
    }

    #[test]
    fn a_change_is_on_the_disk_and_keeps_what_it_does_not_know() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("standby.json"), r#"{"zoom": 1, "minutes": 5, "after": [1]}"#).unwrap();
        let first = store(folder.path());
        set(&first, 10).unwrap();
        let text = fs::read_to_string(first.path()).unwrap();
        assert_eq!(text, "{\n  \"minutes\": 10,\n  \"zoom\": 1,\n  \"after\": [\n    1\n  ]\n}\n");
        assert_eq!(store(folder.path()).read().minutes, 10);
    }

    #[test]
    fn values_are_brought_into_range_when_read_and_when_written() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("standby.json"), r#"{"minutes": 900}"#).unwrap();
        let store = store(folder.path());
        assert_eq!(store.read().minutes, 60);
        set(&store, 700).unwrap();
        assert!(fs::read_to_string(store.path()).unwrap().contains("60"));
    }

    // architecture D9
    #[test]
    fn a_broken_file_is_kept_aside_before_it_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("standby.json"), "{ torn").unwrap();
        let store = store(folder.path());
        assert!(matches!(store.load(), Loaded::Unreadable(_)));
        assert_eq!(*store.read(), Standby::default());
        assert!(aside(folder.path()).is_empty(), "reading changes nothing");

        set(&store, 3).unwrap();
        let kept = aside(folder.path());
        assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "{ torn");
        assert!(matches!(store.load(), Loaded::Good(_)));
        set(&store, 4).unwrap();
        assert_eq!(aside(folder.path()).len(), 1);
    }

    #[test]
    fn a_missing_file_is_not_a_broken_one_and_an_unplugged_disk_is() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(store(folder.path()).load(), Loaded::Missing);

        let unplugged = store(&folder.path().join("unplugged"));
        assert!(matches!(unplugged.load(), Loaded::Unreadable(_)));
        assert!(set(&unplugged, 3).is_err());
        assert_eq!(unplugged.read().minutes, 0, "a failed write changes nothing in memory");
    }

    #[test]
    fn a_disk_that_goes_away_does_not_make_the_box_forget() {
        let folder = tempfile::tempdir().unwrap();
        let (here, away) = (folder.path().join("data"), folder.path().join("away"));
        fs::create_dir(&here).unwrap();
        let store = store(&here);
        set(&store, 12).unwrap();
        fs::rename(&here, &away).unwrap();
        assert_eq!(store.read().minutes, 12);
        assert!(set(&store, 13).is_err());
        fs::rename(&away, &here).unwrap();
        set(&store, 14).unwrap();
        assert_eq!(store.read().minutes, 14);
        assert!(aside(&here).is_empty(), "the file was good all along");
    }

    #[test]
    fn a_change_from_outside_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        set(&store, 1).unwrap();
        fs::write(store.path(), r#"{"minutes": 2}"#).unwrap();
        let later = SystemTime::now() + Duration::from_secs(2);
        fs::File::options().write(true).open(store.path()).unwrap().set_modified(later).unwrap();
        assert_eq!(store.read().minutes, 2);
    }

    #[test]
    fn a_refused_change_writes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        let refused = store.change(|standby| -> Result<()> {
            standby.minutes = 9;
            Err(Error::bad_request("no"))
        });
        assert!(refused.is_err());
        assert_eq!(store.read().minutes, 0);
        assert!(!store.path().exists());
    }

    #[cfg(unix)]
    fn set_rights(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Whoever runs as root reads everything: these tests then say nothing.
    #[cfg(unix)]
    fn is_unreadable(path: &Path) -> bool {
        fs::read(path).is_err()
    }

    // architecture D9
    #[cfg(unix)]
    #[test]
    fn a_good_file_that_could_not_be_read_for_an_instant_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        fs::write(store.path(), r#"{"minutes": 7, "zoom": 8}"#).unwrap();
        set_rights(store.path(), 0o000);
        if !is_unreadable(store.path()) {
            return;
        }
        assert!(matches!(store.load(), Loaded::Unreadable(_)));
        assert!(set(&store, 1).is_err(), "nobody knows what the file holds");
        set_rights(store.path(), 0o600);
        assert_eq!(store.read().minutes, 7, "read again, although its date is the same");
        set(&store, 1).unwrap();
        assert!(fs::read_to_string(store.path()).unwrap().contains("\"zoom\": 8"));
        assert!(aside(folder.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_private_store_writes_for_this_account_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let store: JsonStore<Standby> = JsonStore::new_private(folder.path().join("auth.json"), |_| {});
        set(&store, 1).unwrap();
        assert_eq!(fs::metadata(store.path()).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_of_a_broken_file_is_for_this_account_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        fs::write(store.path(), "{ torn, with a password").unwrap();
        set_rights(store.path(), 0o600);
        set(&store, 1).unwrap();
        let kept = aside(folder.path()).remove(0);
        assert_eq!(fs::metadata(kept).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
