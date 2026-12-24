use std::{fs, time::Duration};

use platform::{Os, PackageSource};
use serde_json::json;

use super::*;
use crate::server::testing::TestServer;

struct Pc {
    server: TestServer,
    pack: Arc<Pack>,
}

fn pc(emulator: &str) -> Pc {
    let pack = json!({"id": "gc", "kind": "emulator", "label": "GC", "platform": "GC", "color": "#00439c",
        "install": {"provider": "flatpak", "appIds": ["org.example.Emu"]},
        "perGame": {"supported": true, "path": "@HOME@/emu/@GAMEID@.ini", "format": "ini", "key": "gcwii",
            "merge": "own-keys", "profiles": [{"gameId": "GAME01", "label": "Meadow", "why": "x",
                "emulator": emulator, "settings": {"Video": {"Sky": true, "Scale": 2, "Mode": "fast"}}}]}});
    Pc { server: TestServer::start(), pack: Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap()) }
}

impl Pc {
    fn title(&self, id: &str) -> Option<Title> {
        let system = SystemId::parse("GC").unwrap();
        Title::named(&self.server.app, &system, &self.pack, id.to_owned()).unwrap()
    }

    fn game(&self) -> Title {
        self.title("GAME01").unwrap()
    }

    fn start_game(&self) {
        self.game().apply(&self.server.app, &Deadline::after(Duration::from_secs(5))).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.server.app.paths.roots().home.join("emu").join(name)
    }

    fn install_version_1(&self) {
        let source = PackageSource::Flatpak { app_ids: vec!["org.example.Emu".into()], overrides: vec![] };
        self.server.app.machine.packages.install(&source, &mut |_| {}).unwrap();
    }

    fn write(&self, text: &str) {
        fs::create_dir_all(self.file("")).unwrap();
        fs::write(self.file("GAME01.ini"), text).unwrap();
    }

    fn text(&self) -> Option<String> {
        fs::read_to_string(self.file("GAME01.ini")).ok()
    }

    fn record(&self) -> Option<Value> {
        let record = self.server.app.paths.per_game().join("gc/GAME01.json");
        serde_json::from_slice(&fs::read(record).ok()?).ok()
    }
}

const OWN: &str = "; mine\r\n[Video]\r\nSky=false\r\nDepth = 9\r\n";
const WITH: &str = "; mine\r\n[Video]\r\nSky=true\r\nDepth = 9\r\nScale = 2\r\nMode = fast\r\n";

// spec 04 R20, R21, R22, R23, R24
#[test]
fn a_preset_is_merged_once_and_undone_to_the_byte() {
    let pc = pc(">=1");
    pc.write(OWN);
    pc.start_game();
    assert_eq!(pc.text().as_deref(), Some(WITH));
    let backup = || fs::read_to_string(pc.file("GAME01.ini.bak-pergame")).unwrap();
    assert_eq!(backup(), OWN);
    assert_eq!(
        pc.record().unwrap(),
        json!({"createdFile": false, "profileApplied": "GAME01", "source": "profile",
        "restore": {"Video": {"Sky": "false", "Mode": null, "Scale": null}},
        "settings": {"Video": {"Sky": true, "Scale": 2, "Mode": "fast"}}})
    );

    // The emulator is installed again: its files are gone, the settings are not.
    fs::remove_file(pc.file("GAME01.ini")).unwrap();
    pc.start_game();
    assert_eq!(pc.text().unwrap(), "[Video]\nSky = true\nScale = 2\nMode = fast\n");
    pc.write(WITH);
    pc.start_game();
    assert_eq!(backup(), OWN, "the copy is the one of before GameCore");

    pc.game().dismiss(&pc.server.app).unwrap();
    assert_eq!(pc.text().as_deref(), Some(OWN), "not the value GameCore wrote");
    assert_eq!(pc.record().unwrap(), json!({"dismissed": true}));
    assert!(!pc.file("GAME02.ini").exists(), "no other game got one");
}

// spec 04 R24, R26
#[test]
fn a_preset_taken_off_stays_off_until_it_is_brought_back() {
    let pc = pc(">=1");
    pc.start_game();
    assert_eq!(pc.record().unwrap()["createdFile"], true);
    pc.game().dismiss(&pc.server.app).unwrap();
    assert_eq!(pc.text(), None, "a file GameCore made goes away");
    pc.start_game();
    assert_eq!(pc.text(), None);
    pc.game().bring_back(&pc.server.app, &Deadline::after(Duration::from_secs(5))).unwrap();
    assert!(pc.text().unwrap().contains("Sky = true"));
    assert_eq!(pc.record().unwrap().get("dismissed"), None);

    // What the player changed since in the emulator's own window is his.
    let more = format!("{}Fog = 1\n", pc.text().unwrap());
    pc.write(&more);
    pc.game().dismiss(&pc.server.app).unwrap();
    assert_eq!(pc.text().as_deref(), Some("[Video]\nFog = 1\n"));
}

// spec 04 R26
#[test]
fn a_preset_is_for_one_id_and_for_emulators_new_enough() {
    let pc = pc(">=2");
    pc.install_version_1();
    assert_eq!(pc.game().version(&pc.server.app).as_deref(), Some("1.0"));
    pc.start_game();
    assert_eq!((pc.text(), pc.record()), (None, None), "offered, not given");
    assert!(pc.game().preset().is_some() && pc.title("game01").unwrap().preset().is_none());
}

// spec 04 R25
#[test]
fn an_id_that_is_no_file_name_is_refused() {
    let pc = pc(">=1");
    for bad in ["", "../x", "a/b", r"a\b", ".x", "a b", "a\n", "é"] {
        assert!(pc.title(bad).is_none(), "{bad:?}");
    }
    assert!(pc.title("BLUS-30443_v1.0").is_some());
}

// spec 04 R25
#[test]
fn a_damaged_record_is_a_game_without_settings_and_a_folder_in_the_way_is_an_error() {
    let pc = pc(">=1");
    let folder = pc.server.app.paths.per_game().join("gc");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("GAME01.json"), "{ no").unwrap();
    assert!(pc.game().record().settings.is_empty());
    pc.start_game();
    assert!(pc.text().unwrap().contains("Sky = true"));

    fs::remove_file(pc.file("GAME01.ini")).unwrap();
    fs::create_dir(pc.file("GAME01.ini")).unwrap();
    assert!(pc.game().apply(&pc.server.app, &Deadline::after(Duration::from_secs(5))).is_err());
    let known = pc.record();
    assert!(pc.game().dismiss(&pc.server.app).is_err());
    assert_eq!(pc.record(), known, "what is not undone is not forgotten");
}

#[test]
fn nothing_is_written_once_the_game_started() {
    let pc = pc(">=1");
    pc.write(OWN);
    let deadline = Deadline::after(Duration::from_secs(5));
    deadline.close();
    assert!(pc.game().apply(&pc.server.app, &deadline).is_err());
    assert_eq!((pc.text().as_deref(), pc.record()), (Some(OWN), None));
}

// spec 04 R20
#[test]
fn a_record_of_the_present_edition_is_read_and_undone() {
    let pc = pc(">=9");
    pc.install_version_1();
    let folder = pc.server.app.paths.per_game().join("gc");
    fs::create_dir_all(&folder).unwrap();
    let record = json!({"createdFile": false, "restore": {"Video": {"Sky": "false", "Mode": null}},
        "settings": {"Video": {"Sky": true, "Mode": "fast"}}, "source": "player", "note": "kept"});
    fs::write(folder.join("GAME01.json"), record.to_string()).unwrap();
    pc.write("[Video]\nSky = true\nMode = fast\n");
    pc.start_game();
    assert_eq!(pc.record().unwrap(), record);
    pc.game().dismiss(&pc.server.app).unwrap();
    assert_eq!(pc.text().as_deref(), Some("[Video]\nSky = false\n"));
    assert_eq!(pc.record().unwrap(), json!({"dismissed": true, "note": "kept"}));
}

// The store would log a disk that was pulled, at the first launch of every new console.
#[test]
fn a_console_without_a_record_yet_is_not_a_pulled_disk() {
    let pc = pc(">=1");
    pc.install_version_1();
    let game = pc.game();
    assert!(game.has_no_folder() && *game.record() == Record::default());
    pc.start_game();
    assert!(!game.has_no_folder() && !game.record().settings.is_empty());
    let config = pc.server.app.paths.config();
    fs::rename(&config, config.with_extension("away")).unwrap();
    assert!(!game.has_no_folder());
}
