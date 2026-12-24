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
