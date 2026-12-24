//! What the installer changed on this PC and the values it replaced: the only proof of what is ours to undo.
//! Spec 11 §3.2.
//!
//! `{"settings": {...}, "<step>": {"<what>": <value before, null when there was none>}}`, as the Python
//! edition for Windows writes it. Never a password.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use platform::files;
use serde_json::{Map, Value};

use crate::former;

const FILE: &str = "install-manifest.json";
const SETTINGS: &str = "settings";

#[derive(Debug)]
pub struct Record {
    path: PathBuf,
    all: Map<String, Value>,
}

impl Record {
    /// Reads it, or the one the Python edition left. Writes nothing.
    ///
    /// # Errors
    /// A record nobody can read: taken for an empty one, what the installer changed would never be undone.
    pub fn open(state: &Path) -> Result<Self> {
        let path = state.join(FILE);
        let all = match files::read_shared(&path) {
            Ok(bytes) => {
                // PowerShell 5.1 writes one now and then.
                let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
                serde_json::from_slice(text)
                    .with_context(|| format!("the install record {} is broken", path.display()))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => former::read(state)?.unwrap_or_default(),
            Err(error) => {
                return Err(error).with_context(|| format!("the install record {}", path.display()));
            }
        };
        Ok(Self { path, all })
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// One setting of the last install.
    pub fn setting(&self, name: &str) -> Option<&str> {
        self.all.get(SETTINGS)?.get(name)?.as_str()
    }

    pub fn set_settings(&mut self, settings: Map<String, Value>) -> Result<()> {
        self.all.insert(SETTINGS.to_owned(), settings.into());
        self.save()
    }

    /// What a step noted. `None`: it changed nothing on this PC.
    pub fn step(&self, step: &str) -> Option<&Map<String, Value>> {
        self.all.get(step)?.as_object()
    }

    /// Notes the value a step is about to replace; `Null` when there is none. Call it **before** the change.
    ///
    /// The first value is kept for good: on a second run, what is there is ours.
    pub fn note(&mut self, step: &str, what: &str, before: impl Into<Value>) -> Result<()> {
        if self.step(step).is_some_and(|noted| noted.contains_key(what)) {
            return Ok(());
        }
        self.write(step, what, before.into())
    }

    /// Notes, or notes again, something that is not a value to put back.
    pub fn write(&mut self, step: &str, what: &str, value: Value) -> Result<()> {
        let noted = self.all.entry(step).or_insert_with(|| Map::new().into());
        let Some(noted) = noted.as_object_mut() else {
            bail!("the install record {}: {step} is not a list of values", self.path.display())
        };
        noted.insert(what.to_owned(), value);
        self.save()
    }

    /// The change `what` was undone.
    pub fn forget(&mut self, step: &str, what: &str) -> Result<()> {
        let Some(noted) = self.all.get_mut(step).and_then(Value::as_object_mut) else { return Ok(()) };
        noted.shift_remove(what);
        if noted.is_empty() {
            self.all.shift_remove(step);
        }
        self.save()
    }

    /// The whole step was undone.
    pub fn forget_step(&mut self, step: &str) -> Result<()> {
        if self.all.shift_remove(step).is_some() { self.save() } else { Ok(()) }
    }

    /// Everything was undone. The record of the Python edition goes too, or it would be read again.
    pub fn delete(self) -> Result<()> {
        let state = self.path.parent().unwrap_or(Path::new(""));
        for path in former::files().map(|name| state.join(name)).chain([self.path.clone()]) {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(error).with_context(|| path.display().to_string());
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn save(&self) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(&self.all)?;
        bytes.push(b'\n');
        files::write_atomically(&self.path, &bytes)
            .with_context(|| format!("the install record {} cannot be written", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // spec 11 R1, R2
    #[test]
    fn the_first_value_is_kept_over_every_later_run() {
        let state = tempfile::tempdir().unwrap();
        let mut record = Record::open(state.path()).unwrap();
        record.note("power", "button", 3).unwrap();
        record.note("power", "wake", Value::Null).unwrap();
        let mut again = Record::open(state.path()).unwrap();
        again.note("power", "button", 1).unwrap();
        again.note("power", "wake", 1).unwrap();
        let found = Record::open(state.path()).unwrap();
        assert_eq!(Value::from(found.step("power").unwrap().clone()), json!({"button": 3, "wake": null}));
    }

    #[test]
    fn an_undone_step_leaves_nothing() {
        let state = tempfile::tempdir().unwrap();
        let mut record = Record::open(state.path()).unwrap();
        record.note("a", "x", 1).unwrap();
        record.note("b", "y", 1).unwrap();
        record.forget("a", "x").unwrap();
        record.forget_step("b").unwrap();
        assert!(Record::open(state.path()).unwrap().is_empty());
    }

    // spec 11 R3
    #[test]
    fn a_broken_record_is_an_error_and_never_an_empty_one() {
        let state = tempfile::tempdir().unwrap();
        fs::write(state.path().join(FILE), "{ torn").unwrap();
        assert!(Record::open(state.path()).unwrap_err().to_string().contains("is broken"));
        assert_eq!(fs::read_to_string(state.path().join(FILE)).unwrap(), "{ torn");
    }

    #[test]
    fn the_record_of_the_python_edition_for_windows_is_read_with_its_mark() {
        let state = tempfile::tempdir().unwrap();
        let text = "\u{feff}{\"settings\": {\"CodeRoot\": \"C:\\\\Program Files\\\\GameCore\"}, \"configure-power\": {\"HiberbootEnabled\": 1}}";
        fs::write(state.path().join(FILE), text).unwrap();
        let mut record = Record::open(state.path()).unwrap();
        assert_eq!(record.setting("CodeRoot"), Some(r"C:\Program Files\GameCore"));
        record.note("configure-power", "HiberbootEnabled", 0).unwrap();
        assert_eq!(record.step("configure-power").unwrap()["HiberbootEnabled"], 1);
    }

    #[test]
    fn the_record_of_the_python_edition_for_linux_is_carried_over_at_the_first_note() {
        let state = tempfile::tempdir().unwrap();
        fs::write(state.path().join("manifest.env"), "USER_NAME=player\nUSER_CREATED=1\n").unwrap();
        Record::open(state.path()).unwrap().note("x", "y", 1).unwrap();
        fs::remove_file(state.path().join("manifest.env")).unwrap();
        let record = Record::open(state.path()).unwrap();
        assert_eq!(record.setting("ConsoleUser"), Some("player"));
        assert_eq!(record.step(former::STEP).unwrap()["USER_CREATED"], "1");
        fs::write(state.path().join("manifest.env"), "USER_NAME=player\n").unwrap();
        record.delete().unwrap();
        assert!(Record::open(state.path()).unwrap().is_empty());
    }
}
