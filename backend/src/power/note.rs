//! What the PC had before GameCore changed it, on the disk before it is changed. The first value is never
//! written over: it is the owner's. No file: nothing was taken.

use std::{io::ErrorKind, path::PathBuf};

use platform::files;
use serde_json::{Map, Value};

use crate::foundation::errors::Result;

pub struct Note {
    path: PathBuf,
}

impl Note {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Only what has one of these names: a note of the other system says nothing here. Empty: no note.
    /// `Err`: there may be one, so nothing may be written over it, nor changed on the PC.
    pub fn read(&self, names: &[&str]) -> Result<Map<String, Value>> {
        let bytes = match files::read_shared(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            answer => answer?,
        };
        let mut note: Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
        note.retain(|name, value| names.contains(&name.as_str()) && !value.is_null());
        Ok(note)
    }

    pub fn write(&self, note: &Map<String, Value>) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(note)?;
        bytes.push(b'\n');
        Ok(files::write_atomically(&self.path, &bytes)?)
    }

    pub fn forget(&self) -> Result<()> {
        Ok(files::remove_or_empty(&self.path)?)
    }
}

#[cfg(test)]
mod tests {
    /// It may hold the only copy of the owner's values: unreadable is not empty.
    #[cfg(unix)]
    #[test]
    fn a_note_that_cannot_be_read_is_neither_deleted_nor_written_over() {
        use std::{fs, os::unix::fs::PermissionsExt};

        use platform::{IdleTimers, Os};
        use serde_json::json;

        use super::*;
        use crate::power::{idle_timers, saving};

        let folder = tempfile::tempdir().unwrap();
        let note = |name: &str| Note::new(folder.path().join(name));
        let (timers, plan) = (note("timers"), note("plan"));
        let machine = platform::fake(folder.path(), Os::Windows);
        let screen = &*machine.screen;
        idle_timers::claim(screen, &timers).unwrap();
        saving::save(screen, &plan).unwrap();
        let noted = [&timers, &plan].map(|note| fs::read(&note.path).unwrap());
        // Something else has changed them since: a claim has work to do.
        let other = json!({"windows_timeouts":
            {"display_ac": 60, "display_dc": 0, "sleep_ac": 0, "sleep_dc": 0}});
        screen.set_idle_timers(&IdleTimers(other)).unwrap();
        let allow = |mode| {
            for note in [&timers, &plan] {
                fs::set_permissions(&note.path, fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        allow(0o000);
        if fs::read(&plan.path).is_ok() {
            return; // Root reads everything.
        }
        let calls = || machine.fake.as_ref().unwrap().calls();
        let before = calls();
        assert!(idle_timers::claim(screen, &timers).is_err());
        assert!(idle_timers::release(screen, &timers).is_err());
        assert!(saving::save(screen, &plan).is_err());
        assert!(saving::restore(screen, &plan, true).is_err());
        assert_eq!(calls(), before, "nothing is changed that is not known");
        allow(0o600);
        assert_eq!([&timers, &plan].map(|note| fs::read(&note.path).unwrap()), noted);
    }
}
