//! Tiles and scripts for the tests of this feature.

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::Os;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::permission::{hex, key, list_file};
use crate::{
    foundation::{RunId, SystemId},
    library,
    packs::Tile,
    profiles,
    server::testing::TestServer,
};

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

    /// Writes the list as the Python edition does.
    pub fn allow(&self, path: &Path) {
        let list = json!({ key(path): hex(&Sha256::digest(fs::read(path).unwrap())) });
        let file = list_file(&self.server.app.paths);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec_pretty(&list).unwrap()).unwrap();
    }
}

// spec 02 R57, R61
#[test]
fn a_port_is_listed_whatever_its_console_lists() {
    for (system, port, refused) in
        [(Os::Linux, "Zelda.sh", "Sent.sh"), (Os::Windows, "Zelda.cmd", "Sent.cmd")]
    {
        let shelf = Shelf::on(system);
        shelf.file(&format!("ps3/{refused}"), "sent over the network");
        shelf.file("ps3/Meadow.iso", "");
        fs::create_dir(shelf.data().join("emu/ps3/Tower")).unwrap();
        let script = shelf.file(&format!("ps3/{port}"), "# allowed");
        shelf.allow(&script);
        for (rules, others) in [
            (json!({"extensions": ["*.iso"]}), vec!["Meadow.iso"]),
            (json!({"scanDirs": true}), vec!["Tower"]),
            (json!({"extensions": [], "portsOnly": true}), vec![]),
        ] {
            let mut row = json!({"id": "ps3", "type": "emulator", "label": "PS3", "romsPath": "emu/ps3/"});
            row.as_object_mut().unwrap().extend(rules.as_object().unwrap().clone());
            let grid = shelf.server.app.paths.config_file("systems.json");
            platform::files::write_atomically(&grid, json!([row]).to_string().as_bytes()).unwrap();
            let shown = library::list(&shelf.server.app, &SystemId::parse("ps3").unwrap()).unwrap();
            let names: Vec<&str> = shown.iter().map(|game| game.filename.as_str()).collect();
            assert_eq!(names, [others, vec![port]].concat(), "{row}");
            let game = shown.last().unwrap();
            assert_eq!((game.display_name.as_str(), game.ext.as_str()), ("Zelda", ""));
        }
    }
}

/// Also beside a launch hook, a BIOS that is required and an emulator that is shared or not there.
#[test]
fn no_pack_prevents_a_port() {
    for (system, port) in [(Os::Linux, "Zelda.sh"), (Os::Windows, "Zelda.cmd")] {
        let server = crate::packs::testing::shipped(system);
        let shelf = Shelf { server };
        let app = &shelf.server.app;
        let packs = crate::packs::every_pack(app).unwrap().into_iter().map(|listed| listed.pack);
        let consoles: Vec<_> = packs
            .filter(|pack| pack.kind == crate::packs::PackKind::Emulator && pack.superseded_by.is_empty())
            .map(|pack| pack.id.clone())
            .collect();
        crate::packs::add_tiles(app, &consoles).unwrap();
        let tiles = crate::packs::tiles(app).unwrap();
        for id in &consoles {
            let tile =
                tiles.iter().find(|tile| tile.id == SystemId::from(id)).unwrap_or_else(|| panic!("{id}"));
            let folder = app.paths.resolve_data_path(tile.roms_path.as_ref().unwrap()).unwrap();
            fs::create_dir_all(&folder).unwrap();
            let script = folder.join(port);
            fs::write(&script, "# allowed").unwrap();
            shelf.allow(&script);
            let games = library::list(app, &tile.id).unwrap();
            assert!(games.iter().any(|game| game.filename == port), "{id}: not listed");
            let plan = super::plan(app, tile, &script).unwrap().unwrap_or_else(|| panic!("{id}: no port"));
            assert!(plan.pack.is_none() && plan.port.is_some(), "{id}: the emulator has its say");
        }
    }
}

// spec 02 R64
// spec 05 R63, R64
#[tokio::test]
async fn the_saves_a_script_declares_are_those_of_who_plays() {
    let shelf = Shelf::on(Os::Windows);
    let app = &shelf.server.app;
    let people = json!({"active": "b2", "profiles": [
        {"id": "a1", "name": "Maple", "primary": true}, {"id": "b2", "name": "Robin", "primary": false}]});
    let book = app.paths.profiles().join("profiles.json");
    fs::create_dir_all(book.parent().unwrap()).unwrap();
    fs::write(book, people.to_string()).unwrap();

    let console = tile("ps3", "PS3", &["*.iso"]);
    let first = shelf.file("ps3/U1.cmd", "rem gamecore-saves: ../../ports/U/saves\r\nu1.exe");
    shelf.allow(&first);
    let plan = super::plan(app, &console, &first).unwrap().unwrap();
    let saves = shelf.data().join("ports/U/saves");
    // Missing, then a file: his saves would be mixed with the first profile's.
    assert!(profiles::place_saves(app, RunId(1), &plan).await.is_err());
    fs::create_dir_all(saves.parent().unwrap()).unwrap();
    fs::write(&saves, "").unwrap();
    assert!(profiles::place_saves(app, RunId(2), &plan).await.is_err());

    fs::remove_file(&saves).unwrap();
    fs::create_dir(&saves).unwrap();
    fs::write(saves.join("1.sav"), "maple").unwrap();
    profiles::place_saves(app, RunId(3), &plan).await.unwrap();
    let his = platform::files::link_target(&saves).unwrap();
    assert_eq!(his.file_name().unwrap().to_string_lossy(), super::save_folder_name(&saves));
    assert!(!saves.join("1.sav").exists());
    // Another port of the same folder starts before the end of the first is seen.
    profiles::place_saves(app, RunId(4), &plan).await.unwrap();
    profiles::release_saves(app, RunId(3)).await.unwrap();
    assert!(platform::files::is_link(&saves));
    fs::remove_file(list_file(&app.paths)).unwrap();
    assert!(super::plan(app, &console, &first).is_err());
    profiles::release_saves(app, RunId(4)).await.unwrap();
    assert_eq!(fs::read_to_string(saves.join("1.sav")).unwrap(), "maple");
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
