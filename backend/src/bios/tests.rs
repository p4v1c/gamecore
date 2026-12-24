//! A console with an empty BIOS folder and every system on its grid. The files, keys and firmwares are all
//! made up; a known hash is the hash of a made-up file, added to the table.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use md5::{Digest, Md5};
use platform::Os;
use serde_json::{Value, json};

use super::{
    identify::KnownFile,
    intake,
    place::{Outcome, Row},
    watch::{Grid, Memory, Watcher, memory_file},
};
use crate::{App, emulators::testing::zip_of, packs::Pack, server::testing::TestServer};

pub const PS2_SIZE: usize = 4 << 20;

pub fn md5(bytes: &[u8]) -> String {
    Md5::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn padded(start: &[u8], size: usize) -> Vec<u8> {
    let mut bytes = start.to_vec();
    bytes.resize(size, 0);
    bytes
}

pub fn known_ps2() -> Vec<u8> {
    padded(b"made-up ps2 image", PS2_SIZE)
}

pub fn ps1() -> Vec<u8> {
    padded(b"Sony Computer Entertainment Inc", 512 << 10)
}

pub fn prod_keys(digit: &str) -> Vec<u8> {
    format!("header_key = {}\nmaster_key_00 = {}\n", digit.repeat(64), "b".repeat(32)).into()
}

pub fn ds_firmware(size: usize, console: u8) -> Vec<u8> {
    let mut start = padded(b"\0\0\0\0\0\0\0\0MACP", 0x1D);
    start.push(console);
    padded(&start, size)
}

/// Pieces of a Switch firmware: name and content.
pub fn pieces(count: usize, salt: &str) -> Vec<(String, Vec<u8>)> {
    let piece = |number| {
        let content = format!("{salt}nca {number}").into_bytes();
        (format!("{}.nca", md5(&content)), content)
    };
    (0..count).map(piece).collect()
}

pub fn zipped(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    zip_of(&files.iter().map(|(name, bytes)| (name.as_str(), bytes)).collect::<Vec<_>>())
}

pub fn pack(id: &str, bios: Value, more: Value) -> Arc<Pack> {
    let mut json = json!({"id": id, "kind": "emulator", "label": format!("The {id}"), "platform": "X",
        "color": "#112233", "windows": {}, "bios": bios});
    json.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    Arc::new(Pack::read(json, Os::Windows).unwrap().unwrap())
}

pub struct Console {
    pub server: TestServer,
    pub grid: Grid,
    pub watcher: Watcher,
    /// What was asked of the firmware installer: the pack, how many files, whether they replace.
    pub installs: Arc<Mutex<Vec<(String, usize, bool)>>>,
}

impl Console {
    pub fn new() -> Self {
        Self::on(Os::Windows)
    }

    pub fn on(system: Os) -> Self {
        let any = |dir: &str| json!({"dir": dir, "anyFile": {"required": true, "note": "An image."}});
        let packs = [
            pack("duckstation", any("@EMULATORS@/duckstation/bios"), json!({})),
            pack("pcsx2", any("@EMULATORS@/pcsx2/bios"), json!({})),
            pack("gamecube", any("@EMULATORS@/dolphin/User"), json!({})),
            pack("melonds", any("@EMULATORS@/melonds"), json!({})),
            pack("cemu", any("@EMULATORS@/cemu"), json!({})),
            pack("rpcs3", any("@EMULATORS@/rpcs3/fw"), json!({})),
            pack("switch", any("@EMULATORS@/switch/system"), json!({})),
            pack("ryujinx", any("@EMULATORS@/switch/system"), json!({"supersededBy": ["switch"]})),
            pack(
                "naomi",
                json!({"dir": "@EMULATORS@/retroarch/system",
                    "files": [{"file": "dc/naomi.zip", "required": true, "note": "The set."}]}),
                json!({}),
            ),
        ];
        let packs: BTreeMap<_, _> =
            packs.into_iter().map(|pack| (pack.id.as_str().to_owned(), pack)).collect();
        let grid = Grid { live: packs.keys().cloned().collect(), packs };
        let mut watcher = Watcher::default();
        let known = known_ps2();
        let names = vec!["ps2-known.bin".into()];
        watcher.table.add(md5(&known), KnownFile { system: "pcsx2".into(), size: PS2_SIZE as u64, names });
        watcher.is_game_on = Box::new(|_| false);
        // The disk of the PC that tests may be nearly full.
        watcher.limits.spare_room = 0;
        let installs = Arc::new(Mutex::new(Vec::new()));
        let server = TestServer::on(system);
        fs::create_dir(server.app.paths.bios()).unwrap();
        let mut console = Self { server, grid, watcher, installs };
        console.answer_installs(Outcome::Filed);
        console
    }

    /// What the firmware installer answers from now on.
    pub fn answer_installs(&mut self, outcome: Outcome) {
        let installs = self.installs.clone();
        self.watcher.install = Box::new(move |_, pack, files, is_replacing| {
            installs.lock().unwrap().push((pack.id.as_str().to_owned(), files.len(), is_replacing));
            Ok((outcome, String::new()))
        });
    }

    pub fn app(&self) -> &App {
        &self.server.app
    }

    pub fn put(&self, files: &[(&str, &[u8])]) {
        for (name, content) in files {
            let path = self.dropped(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    /// The rows of one look at these files, and those already there.
    pub fn drop(&mut self, files: &[(&str, &[u8])]) -> Vec<Row> {
        self.put(files);
        self.look()
    }

    pub fn look(&mut self) -> Vec<Row> {
        let dropped = intake::listing(&self.app().paths.bios(), &self.watcher.limits);
        self.watcher.look(&self.server.app, &self.grid, &dropped).unwrap().unwrap()
    }

    /// The outcome of the only file.
    pub fn outcome(&mut self) -> Outcome {
        let rows = self.look();
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].outcome
    }

    pub fn choose(&self, file: &str) {
        self.app().bios.folder.chosen.lock().unwrap().insert(file.into());
    }

    pub fn dropped(&self, name: &str) -> PathBuf {
        self.app().paths.bios().join(name)
    }

    pub fn placed(&self, name: &str) -> PathBuf {
        self.app().paths.emulators().join(name)
    }

    /// What is under `.replaced`, sorted.
    pub fn set_aside(&self) -> Vec<Vec<u8>> {
        let mut folders = vec![self.dropped(".replaced")];
        let mut found = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                match entry.path().is_dir() {
                    true => folders.push(entry.path()),
                    false => found.push(fs::read(entry.path()).unwrap()),
                }
            }
        }
        found.sort();
        found
    }

    pub fn memory(&self) -> Memory {
        Memory::read(&memory_file(self.app()))
    }
}

pub fn of<'a>(rows: &'a [Row], file: &str) -> &'a Row {
    rows.iter().find(|row| row.file == file).unwrap_or_else(|| panic!("no row for {file}: {rows:?}"))
}
