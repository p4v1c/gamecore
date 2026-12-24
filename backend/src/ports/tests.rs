//! Tiles and scripts for the tests of this feature.

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::Os;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::permission::{hex, key, list_file};
use crate::{packs::Tile, server::testing::TestServer};

pub fn tile(id: &str, label: &str, extensions: &[&str]) -> Tile {
    serde_json::from_value(json!({
        "id": id, "type": "emulator", "label": label, "romsPath": format!("emu/{id}/"), "extensions": extensions,
    }))
    .unwrap()
}

pub struct Shelf {
    pub server: TestServer,
}

impl Shelf {
    pub fn on(system: Os) -> Self {
        Self { server: TestServer::on(system) }
    }

    pub fn data(&self) -> PathBuf {
        self.server.app.paths.roots().data.clone()
    }

    /// `<console>/<file>`.
    pub fn file(&self, place: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.data().join("emu").join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    /// Writes the list as the present edition does.
    pub fn allow(&self, path: &Path) {
        let list = json!({ key(path): hex(&Sha256::digest(fs::read(path).unwrap())) });
        let file = list_file(&self.server.app.paths);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec_pretty(&list).unwrap()).unwrap();
    }
}

// spec 02 R66
// spec 05 R61
#[test]
fn nothing_else_writes_the_list_or_starts_the_command() {
    fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|suffix| suffix == "rs") {
                found.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 50);
    let naming = |words: &[&str]| -> Vec<String> {
        let mut names: Vec<String> = files
            .iter()
            .filter(|file| {
                let text = fs::read_to_string(file).unwrap();
                words.iter().any(|word| text.contains(word))
            })
            .map(|file| file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .filter(|name| !name.ends_with("tests.rs"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(naming(&["native-ports.json"]), ["ports/permission.rs"]);
    assert_eq!(naming(&["list_file"]), ["ports/command/questions.rs", "ports/permission.rs"]);
    assert_eq!(naming(&["port_command"]), ["cli.rs", "ports/command/mod.rs", "ports/mod.rs"]);
    assert_eq!(naming(&["give_permission"]), ["ports/command/questions.rs"]);
}
