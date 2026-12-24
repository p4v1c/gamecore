//! Whether the owner allowed a file, by its content. Read again at each question: a file replaced since is
//! refused, whatever its date and its size say.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use platform::{PortPermission, files};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::{App, foundation::paths::Paths};

const LIST: &str = "native-ports.json";
/// A script or a shortcut is a few hundred bytes. Past this it is something else, and reading it at every
/// listing would stall the library.
const LONGEST: u64 = 1 << 20;

/// The key of a file, and the SHA-256 of what was allowed.
pub type Allowed = Map<String, Value>;

/// One reading of a file: every decision about it is taken on the same bytes.
pub struct Script {
    pub text: Vec<u8>,
    /// There is more: too long to be a script.
    pub is_cut: bool,
}

impl Script {
    pub fn open(path: &Path) -> io::Result<Self> {
        // A pipe would never answer.
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
        }
        Self::read(&File::open(path)?)
    }

    pub fn read(file: &File) -> io::Result<Self> {
        let mut text = Vec::new();
        file.take(LONGEST + 1).read_to_end(&mut text)?;
        let is_cut = text.len() as u64 > LONGEST;
        Ok(Self { text, is_cut })
    }

    pub fn sha256(&self) -> [u8; 32] {
        Sha256::digest(&self.text).into()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `<its folder>/<its name>`: the player's folder can move to another disk without a permission being lost.
pub fn key(path: &Path) -> String {
    let name = |path: Option<&Path>| {
        path.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
    };
    format!("{}/{}", name(path.parent()), name(Some(path))).to_lowercase()
}

pub fn list_file(paths: &Paths) -> std::path::PathBuf {
    paths.config_file(LIST)
}

/// A file that is absent, damaged or cannot be read allows nothing.
pub fn allowed_files(paths: &Paths) -> Allowed {
    let bytes = files::read_shared(&list_file(paths)).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// `script` is what `path` held a moment ago. What the system cannot tell is not allowed.
pub fn is_allowed(app: &App, path: &Path, script: &Script) -> bool {
    match app.machine.ports.permission(path) {
        Ok(PortPermission::Allowed) => true,
        Ok(PortPermission::NotAllowed) => false,
        Ok(PortPermission::IfListed) => {
            let expected = allowed_files(&app.paths).remove(&key(path));
            !script.is_cut && expected.is_some_and(|expected| expected == hex(&script.sha256()))
        }
        Err(error) => {
            log::warn!("{}: is it allowed? {error}", path.display());
            false
        }
    }
}
