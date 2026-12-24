//! A PC with the old shared tiles: disc dumps of two consoles in one folder, saves beside their games.

use std::{fs, io::Write, path::Path, sync::Arc};

use platform::Os;
use rusqlite::Connection;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::packs::Pack;

const WII: (usize, [u8; 4]) = (0x18, [0x5D, 0x1C, 0x9E, 0xA3]);
const GAMECUBE: (usize, [u8; 4]) = (0x1C, [0xC2, 0x33, 0x9F, 0x3D]);

struct Pc {
    folder: TempDir,
    paths: Paths,
    database: Database,
    packs: Packs,
    removed: BTreeSet<String>,
}

fn disc(id: &str, (at, word): (usize, [u8; 4]), container: &[u8]) -> Vec<u8> {
    let mut header = vec![0; 0x40];
    header[..6].copy_from_slice(id.as_bytes());
    header[at..at + 4].copy_from_slice(&word);
    let mut bytes = container.to_vec();
    if !container.is_empty() {
        bytes.resize(0x58, 0);
    }
    bytes.extend(header);
    bytes
}

fn pack(id: &str, order: u32, extensions: &[&str], more: Value) -> (PackId, Arc<Pack>) {
    let mut fields = json!({"id": id, "kind": "emulator", "label": id, "platform": id, "color": "#000000",
        "order": order, "roms": {"dir": format!("emu/{id}"), "extensions": extensions}});
    fields.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let pack = Pack::read(fields, Os::Linux).unwrap().unwrap();
    (pack.id.clone(), Arc::new(pack))
}

fn all_packs() -> Packs {
    let discs =
        json!({"perGame": {"supported": true, "path": "x/@GAMEID@.ini", "format": "ini", "key": "gcwii"}});
    let with = |more: Value| {
        let mut all = discs.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let frame = |name: &str| json!({"sharesEmulator": "gba", "overlay": {"wmClass": {}, "asset": name}});
    Packs::from([
        pack(
            "dolphin",
            2,
            &["*.iso", "*.rvz", "*.wbfs", "*.zip"],
            with(json!({"sharesEmulator": "gamecube", "supersededBy": ["gamecube", "wii"]})),
        ),
        pack("gamecube", 2, &["*.iso", "*.rvz", "*.zip"], discs.clone()),
        pack("wii", 2, &["*.iso", "*.rvz", "*.wbfs", "*.zip"], with(json!({"sharesEmulator": "gamecube"}))),
        pack(
            "mgba",
            10,
            &["*.gba", "*.gbc", "*.gb", "*.zip"],
            json!({"sharesEmulator": "gba", "supersededBy": ["gba", "gbc", "gb"]}),
        ),
        pack("gba", 10, &["*.gba", "*.zip"], json!({"overlay": {"wmClass": {}, "asset": "gba.png"}})),
        pack("gbc", 10, &["*.gbc", "*.zip"], frame("gbc.png")),
        pack("gb", 10, &["*.gb", "*.zip"], frame("gb.png")),
    ])
}

fn tile(id: &str, extensions: &[&str]) -> Value {
    json!({"id": id, "type": "emulator", "label": id, "romsPath": format!("emu/{id}/"), "extensions": extensions})
}

impl Pc {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        // A `#` ends the address of a database.
        let data = folder.path().join("userdata #1");
        let roots = Roots { root: data.clone(), data: data.clone(), state: data.clone(), home: data };
        let paths = Paths::new(roots);
        let database = Database::new(paths.config_file("playtime.db"));
        let pc = Self { folder, paths, database, packs: all_packs(), removed: BTreeSet::new() };
        pc.put("emu/dolphin/Wind Waker.rvz", &disc("GZLP01", GAMECUBE, b"RVZ\x01"));
        pc.put("emu/dolphin/Mario Kart Wii.rvz", &disc("RMCP01", WII, b"RVZ\x01"));
        pc.put("emu/dolphin/Super Smash Bros. Melee.iso", &disc("GALE01", GAMECUBE, b""));
        pc.put("emu/dolphin/Homebrew.wbfs", &[b"WBFS".as_slice(), &[0; 60]].concat());
        pc.put("emu/dolphin/.gitkeep", b"");
        for name in ["Red.gb", "Red.sav", "Crystal.gbc", "Emerald.gba", "Emerald.sav"] {
            pc.put(&format!("emu/mgba/{name}"), name.as_bytes());
        }
        let mut archive = zip::ZipWriter::new(fs::File::create(pc.at("emu/mgba/Tetris.zip")).unwrap());
        archive.start_file("Tetris.gb", zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(b"x").unwrap();
        archive.finish().unwrap();
        pc.put("emu/covers/dolphin/Wind Waker.webp", b"cover");
        pc.put("emu/covers/dolphin/Super Smash Bros. Melee.webp", b"cover");
        pc.put("emu/metadata/mgba/Emerald.json", b"{}");
        pc.put("emu/gamemedia/mgba/emerald/media.json", b"{}");
        pc.put("config/per-game/dolphin/RMCP01.json", b"{}");
        let grid = json!([
            tile("azahar", &["*.3ds"]),
            tile("dolphin", &["*.iso", "*.rvz", "*.wbfs"]),
            tile("mgba", &["*.gb", "*.gbc", "*.gba", "*.zip"]),
        ]);
        pc.put("config/systems.json", grid.to_string().as_bytes());
        pc.put("config/controller-autoconfig.json", br#"{"enabled": true, "packs": {"dolphin": false}}"#);
        pc.fill_database();
        pc
    }

    /// As the Python edition makes it, `sessions` and all.
    fn fill_database(&self) {
        let connection = Connection::open(self.paths.config_file("playtime.db")).unwrap();
        let columns =
            "game_key TEXT NOT NULL, system_id TEXT NOT NULL, total_secs INTEGER NOT NULL DEFAULT 0,
            session_count INTEGER NOT NULL DEFAULT 0, last_played TEXT";
        connection
            .execute_batch(&format!(
                "CREATE TABLE playtime ({columns}, PRIMARY KEY (system_id, game_key));
                 CREATE TABLE profile_playtime (profile_id TEXT NOT NULL, {columns},
                    PRIMARY KEY (profile_id, system_id, game_key));
                 CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, game_key TEXT NOT NULL,
                    system_id TEXT NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, duration INTEGER);
                 INSERT INTO playtime VALUES ('Mario Kart Wii.rvz', 'dolphin', 13795, 1, NULL),
                    ('dolphin:settings', 'dolphin', 7, 1, NULL), ('Red.gb', 'mgba', 4044, 1, NULL),
                    ('Gone.gba', 'mgba', 60, 1, NULL);
                 INSERT INTO profile_playtime VALUES ('p2', 'Red.gb', 'mgba', 5, 1, NULL);
                 INSERT INTO sessions (game_key, system_id, started_at) VALUES ('Red.gb', 'mgba', 'x');"
            ))
            .unwrap();
    }

    fn at(&self, name: &str) -> PathBuf {
        self.paths.roots().data.join(name)
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// As the file says it.
    fn grid(&self) -> Vec<Value> {
        read_rows(&self.paths.config_file(GRID)).unwrap()
    }

    fn plan(&self) -> Vec<Split> {
        plan::plan(&self.paths, &self.packs, &read_grid(&self.paths, &self.packs).unwrap()).unwrap()
    }

    fn apply(&self) -> Vec<String> {
        let grid = read_grid(&self.paths, &self.packs).unwrap();
        let mut splits = self.plan();
        carry_out(&self.paths, &self.database, &self.packs, &self.removed, &grid, &mut splits, &|new| {
            self.add_tiles(new)
        })
        .unwrap()
    }

    /// As `packs` does it: at the end, and not while an old tile holds the games.
    fn add_tiles(&self, new: &[PackId]) -> Result<Vec<String>> {
        let mut grid = self.grid();
        assert!(!grid.iter().any(|row| ["dolphin", "mgba"].contains(&tiles::id_of(row))));
        grid.extend(new.iter().map(|id| tile(id.as_str(), &[])));
        apply::write_json(&self.paths.config_file("systems.json"), &grid.into())?;
        Ok(Vec::new())
    }

    fn tiles(&self) -> Vec<String> {
        let grid = self.grid();
        grid.iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.at(name)).unwrap()).unwrap()
    }

    fn hours(&self, table: &str) -> Vec<(String, String)> {
        let connection = Connection::open(self.paths.config_file("playtime.db")).unwrap();
        let mut rows =
            connection.prepare(&format!("SELECT system_id, game_key FROM {table} ORDER BY 1, 2")).unwrap();
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(|row| row.unwrap()).collect()
    }

    fn everything(&self) -> BTreeSet<(PathBuf, Vec<u8>)> {
        fn read(folder: &Path, all: &mut BTreeSet<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    read(&entry.path(), all);
                } else {
                    all.insert((entry.path(), fs::read(entry.path()).unwrap()));
                }
            }
        }
        let mut all = BTreeSet::new();
        read(self.folder.path(), &mut all);
        all
    }
}

/// The files, the hours of each table, the bezels chosen.
type Places = (BTreeSet<PathBuf>, [Vec<(String, String)>; 3], Value);

/// Where everything is, without the database's own files.
fn places(pc: &Pc) -> Places {
    let root = &pc.paths.roots().data;
    let names = pc.everything().into_iter().map(|(path, _)| path.strip_prefix(root).unwrap().to_owned());
    (
        names.filter(|name| !name.starts_with("config/playtime.db")).collect(),
        ["playtime", "profile_playtime", "sessions"].map(|table| pc.hours(table)),
        pc.json("config/bezel-choices.json"),
    )
}

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

// spec 02 R68
#[test]
fn a_plan_writes_nothing_and_names_every_save() {
    let pc = Pc::new();
    let before = pc.everything();
    let grid = pc.grid();
    let said = describe(&pc.paths, &pc.packs, &pc.removed, &grid, &pc.plan()).unwrap().join("\n");
    assert_eq!(pc.everything(), before);
    assert!(said.contains("8 game(s) and 2 .sav file(s)") && said.contains("Dry run"), "{said}");
    assert!(said.replace('\\', "/").contains("gb/Red.sav"), "{said}");
}

#[test]
fn each_dump_goes_to_its_real_console() {
    let pc = Pc::new();
    let games: Vec<(String, String)> = pc
        .plan()
        .into_iter()
        .flat_map(|split| split.games)
        .map(|(name, system)| (name, system.to_string()))
        .collect();
    let wanted = pairs(&[
        ("Homebrew.wbfs", "wii"),
        ("Mario Kart Wii.rvz", "wii"),
        ("Super Smash Bros. Melee.iso", "gamecube"),
        ("Wind Waker.rvz", "gamecube"),
        ("Crystal.gbc", "gbc"),
        ("Emerald.gba", "gba"),
        ("Red.gb", "gb"),
        ("Tetris.zip", "gb"),
    ]);
    assert_eq!(games, wanted);
}

// spec 02 R70
#[test]
fn what_is_filed_under_a_game_follows_it() {
    let pc = Pc::new();
    pc.apply();
    for moved in [
        "emu/wii/Mario Kart Wii.rvz",
        "emu/gba/Emerald.sav",
        "emu/covers/gamecube/Wind Waker.webp",
        // Not looked for under `Super Smash Bros`.
        "emu/covers/gamecube/Super Smash Bros. Melee.webp",
        "emu/metadata/gba/Emerald.json",
        "emu/gamemedia/gba/emerald/media.json",
        "config/per-game/wii/RMCP01.json",
    ] {
        assert!(pc.at(moved).is_file(), "{moved}");
    }
    assert_eq!(fs::read(pc.at("emu/gb/Red.sav")).unwrap(), b"Red.sav");
    let left: Vec<_> =
        fs::read_dir(pc.at("emu/dolphin")).unwrap().flatten().map(|it| it.file_name()).collect();
    assert_eq!(left, [".gitkeep"]);
    assert_eq!(pc.tiles(), ["azahar", "gamecube", "wii", "gb", "gba", "gbc"]);
}

// spec 02 R72, spec 04 X1
#[test]
fn the_hours_of_every_profile_and_the_switches_follow() {
    let pc = Pc::new();
    pc.apply();
    let wanted = [
        ("gamecube", "gamecube:settings"),
        ("gb", "Red.gb"),
        ("gba", "Gone.gba"),
        ("wii", "Mario Kart Wii.rvz"),
    ];
    assert_eq!(pc.hours("playtime"), pairs(&wanted));
    assert_eq!(pc.hours("profile_playtime"), pairs(&[("gb", "Red.gb")]));
    assert_eq!(pc.hours("sessions"), pairs(&[("gb", "Red.gb")]));
    assert_eq!(
        pc.json("config/controller-autoconfig.json"),
        json!({"enabled": true, "packs": {"gamecube": false}})
    );
}

// spec 02 R71
#[test]
fn a_second_run_changes_nothing() {
    let pc = Pc::new();
    pc.apply();
    let after = pc.everything();
    assert!(pc.plan().is_empty());
    assert_eq!(pc.everything(), after);
}

// spec 02 R71
#[test]
fn a_dump_nobody_can_read_stays_and_keeps_the_old_tile() {
    let pc = Pc::new();
    pc.put("emu/dolphin/Unknown.iso", &[0; 64]);
    pc.put("emu/dolphin/Unknown.sav", b"s");
    pc.apply();
    assert!(pc.at("emu/dolphin/Unknown.iso").is_file() && pc.at("emu/dolphin/Unknown.sav").is_file());
    assert_eq!(pc.tiles(), ["azahar", "gamecube", "wii", "dolphin", "gb", "gba", "gbc"]);
    let again = pc.plan();
    assert!(again.len() == 1 && again[0].moves.is_empty() && again[0].keeps_tile());
}

// spec 02 R69
#[test]
fn a_save_goes_with_its_game_or_stays_with_it() {
    for taken in ["emu/gb/Red.gb", "emu/gb/Red.sav"] {
        let pc = Pc::new();
        pc.put(taken, b"theirs");
        pc.apply();
        assert_eq!(fs::read(pc.at(taken)).unwrap(), b"theirs");
        assert!(pc.at("emu/mgba/Red.gb").is_file() && pc.at("emu/mgba/Red.sav").is_file(), "{taken}");
        assert!(pc.hours("playtime").contains(&("mgba".to_owned(), "Red.gb".to_owned())));
        assert!(pc.tiles().contains(&"mgba".to_owned()));
    }
}

/// The file came between the plan and the move.
// spec 02 R69
#[test]
fn a_game_that_could_not_move_keeps_its_save_and_its_hours() {
    let pc = Pc::new();
    let mut splits = pc.plan();
    pc.put("emu/gb/Red.gb", b"theirs");
    let split = splits.iter_mut().find(|split| split.old.as_str() == "mgba").unwrap();
    apply::move_files(split);
    apply::move_hours(&pc.database, split).unwrap();
    assert!(split.keeps_tile() && pc.at("emu/mgba/Red.sav").is_file());
    assert!(pc.hours("playtime").contains(&("mgba".to_owned(), "Red.gb".to_owned())));
}

#[test]
fn a_row_already_there_wins() {
    let pc = Pc::new();
    pc.database
        .run(|connection| connection.execute("INSERT INTO playtime VALUES ('Red.gb', 'gb', 1, 1, NULL)", []))
        .unwrap();
    let said = pc.apply().join("\n");
    assert!(said.contains("KEPT playtime mgba/Red.gb"), "{said}");
    assert!(pc.hours("playtime").contains(&("mgba".to_owned(), "Red.gb".to_owned())));
}

#[test]
fn bezels_and_their_choices_follow() {
    let pc = Pc::new();
    pc.put("assets/overlays/mgba/Red (Europe).png", b"bezel");
    pc.put("assets/overlays/mgba.gba.png", b"frame");
    pc.put("config/bezel-choices.json", br#"{"mgba": {"red": "none", "emerald": "mgba.gba"}}"#);
    pc.put("config/bezel-corrections.json", br#"{"mgba/gba@3:2": {"x": 1}, "mgba/other": {}}"#);
    pc.put(
        "config/overlays.json",
        br#"{"mgba": {"label": "mGBA", "overlay_asset": "mgba.png", "hole": {"x": 3}}}"#,
    );
    pc.apply();
    assert!(
        pc.at("assets/overlays/gb/Red (Europe).png").is_file() && pc.at("assets/overlays/gba.png").is_file()
    );
    assert_eq!(pc.json("config/bezel-choices.json"), json!({"gb": {"red": "none"}}));
    assert_eq!(pc.json("config/bezel-corrections.json"), json!({"gba@3:2": {"x": 1}, "mgba/other": {}}));
    let overlays = pc.json("config/overlays.json");
    assert_eq!(
        overlays["gb"],
        json!({"label": "gb", "overlay_asset": "assets/overlays/gb.png", "hole": {"x": 3}})
    );
}

#[test]
fn a_tile_the_owner_took_off_does_not_come_back() {
    let mut pc = Pc::new();
    pc.removed.insert("gbc".to_owned());
    pc.apply();
    assert_eq!(pc.tiles(), ["azahar", "gamecube", "wii", "gb", "gba"]);
}

#[test]
fn tiles_that_cannot_be_added_leave_the_grid_as_it_was() {
    let pc = Pc::new();
    let grid = pc.grid();
    let fail = |_: &[PackId]| Err(Error::unavailable("the grid is busy"));
    carry_out(&pc.paths, &pc.database, &pc.packs, &pc.removed, &grid, &mut pc.plan(), &fail).unwrap_err();
    assert_eq!(pc.grid(), grid);
    pc.apply();
    assert_eq!(pc.tiles(), ["azahar", "gamecube", "wii", "gb", "gba", "gbc"]);
}

// spec 02 R69, R72
#[test]
fn a_cut_after_any_rename_loses_nothing() {
    let start = || {
        let pc = Pc::new();
        pc.put(
            "config/bezel-choices.json",
            br#"{"dolphin": {"mariokartwii": "none"}, "mgba": {"red": "none"}}"#,
        );
        pc
    };
    let whole = start();
    let count: usize = whole.plan().iter().map(|split| split.moves.len()).sum();
    whole.apply();
    for done in 0..=count {
        let pc = start();
        for step in pc.plan().into_iter().flat_map(|split| split.moves).take(done) {
            fs::create_dir_all(step.to.parent().unwrap()).unwrap();
            fs::rename(&step.from, &step.to).unwrap();
        }
        // The power comes back, the command is typed again.
        pc.apply();
        assert_eq!(places(&pc), places(&whole), "cut after {done} of {count}");
    }
}

#[test]
fn a_cut_between_two_writes_of_the_grid_keeps_every_tile() {
    for is_added in [false, true] {
        let pc = Pc::new();
        pc.put("emu/dolphin/Unknown.iso", &[0; 64]);
        let cut = |new: &[PackId]| -> Result<Vec<String>> {
            if is_added {
                pc.add_tiles(new)?;
            }
            panic!("power cut")
        };
        let grid = pc.grid();
        let run = || carry_out(&pc.paths, &pc.database, &pc.packs, &pc.removed, &grid, &mut pc.plan(), &cut);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_err();
        assert!(!pc.tiles().contains(&"dolphin".to_owned()));
        pc.apply();
        assert_eq!(pc.tiles(), ["azahar", "gamecube", "wii", "dolphin", "gb", "gba", "gbc"], "{is_added}");
        assert!(!pc.paths.config_file(GRID_BEFORE).exists());
    }
}

#[test]
fn a_row_that_moved_is_said_when_another_profile_s_stays() {
    let pc = Pc::new();
    pc.database
        .run(|connection| connection.execute("INSERT INTO playtime VALUES ('Red.gb', 'gb', 1, 1, NULL)", []))
        .unwrap();
    let said = pc.apply().join("\n");
    assert!(
        said.contains("MOVED playtime mgba/Red.gb") && said.contains("KEPT playtime mgba/Red.gb"),
        "{said}"
    );
    assert_eq!(pc.hours("profile_playtime"), pairs(&[("gb", "Red.gb")]));
    assert_eq!(pc.hours("sessions"), pairs(&[("gb", "Red.gb")]));
}
