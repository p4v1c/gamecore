//! `config/addons.json`: what is installed. Written here only; the server reads it.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::files;
use serde_json::{Map, Value};

/// What is kept of an `addon.json`.
const KEPT: [&str; 6] = ["label", "description", "version", "type", "service", "path"];

pub struct Registry(PathBuf);

impl Registry {
    pub fn new(data: &Path) -> Self {
        Self(data.join("config/addons.json"))
    }

    pub fn read(&self) -> Result<Map<String, Value>> {
        Ok(read_object(&self.0)?.unwrap_or_default())
    }

    pub fn names(&self) -> Result<Vec<String>> {
        let mut names: Vec<_> = self.read()?.into_iter().map(|(name, _)| name).collect();
        names.sort();
        Ok(names)
    }

    pub fn add(&self, name: &str, manifest: &Map<String, Value>) -> Result<()> {
        let mut entry: BTreeMap<_, _> =
            KEPT.iter().filter_map(|key| Some(((*key).to_owned(), manifest.get(*key)?.clone()))).collect();
        if manifest.get("type").and_then(Value::as_str) == Some("web") {
            entry.insert("port".to_owned(), manifest.get("port").cloned().unwrap_or_default());
        }
        entry.insert("installed_at".to_owned(), crate::update::last::now().into());
        let mut all = self.read()?;
        all.insert(name.to_owned(), entry.into_iter().collect());
        self.write(all)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        let mut all = self.read()?;
        if all.shift_remove(name).is_some() { self.write(all) } else { Ok(()) }
    }

    fn write(&self, all: Map<String, Value>) -> Result<()> {
        let sorted: BTreeMap<_, _> = all.into_iter().collect();
        let mut bytes = serde_json::to_vec_pretty(&sorted)?;
        bytes.push(b'\n');
        fs::create_dir_all(self.0.parent().unwrap_or(Path::new("")))?;
        files::write_atomically(&self.0, &bytes).with_context(|| self.0.display().to_string())
    }
}

/// `None` without a file. A file that cannot be read is an error: written over, it would forget every addon.
pub fn read_object(path: &Path) -> Result<Option<Map<String, Value>>> {
    let bytes = match files::read_shared(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        bytes => bytes.with_context(|| path.display().to_string())?,
    };
    // An archive made on Windows.
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(text).map(Some).with_context(|| format!("{} is broken", path.display()))
}
