//! What the PC had before GameCore changed it, on the disk before it is changed. The first value is never
//! written over: it is the owner's. No file: nothing was taken.

use std::path::PathBuf;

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
    pub fn read(&self, names: &[&str]) -> Map<String, Value> {
        let bytes = files::read_shared(&self.path).unwrap_or_default();
        let mut note: Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
        note.retain(|name, value| names.contains(&name.as_str()) && !value.is_null());
        note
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
