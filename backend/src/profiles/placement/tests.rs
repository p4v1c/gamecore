use std::{env, process::Command, sync::Arc};

use platform::Os;
use serde_json::json;

use super::*;
use crate::{
    foundation::{ProfileId, config::Config},
    launch::{SessionKind, SessionState},
    packs::{Pack, PortScript},
    profiles::testing::plan,
    server::testing::TestServer,
};

const INI: &str = "[UI]\nx = 1\n\n[Cards]\nDir = /owner\n";

/// An emulator that has one option and one folder of saves, on a PC whose first profile played.
struct Pc {
    app: App,
    home: PathBuf,
    data: PathBuf,
}

impl Pc {
    fn new(app: App) -> Self {
        let roots = app.paths.roots();
        Self { home: roots.home.clone(), data: roots.data.clone(), app }
    }

    fn with_saves(server: &TestServer) -> Self {
        let pc = Self::new(server.app.clone());
        for (file, text) in [("emu/emu.ini", INI), ("PSP/SAVEDATA/save", "owner")] {
            let file = pc.home.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        pc
    }

    fn game(&self, dirs: serde_json::Value) -> LaunchPlan {
        let pack = json!({"id": "psp", "kind": "emulator", "label": "PSP", "platform": "PSP", "color": "#00439c",
            "config": {"dest": "@HOME@/emu"},
            "profileSaves": {
                "keys": [{"config": "emu.ini", "section": "Cards", "key": "Dir", "value": "@SAVES@/cards"}],
                "dirs": dirs, "emptySave": ".srm"}});
        plan("psp", "Dr. Comet.iso", Some(Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap())))
    }

    fn usual(&self) -> LaunchPlan {
        self.game(json!([{"path": "@HOME@/PSP/SYSTEM/../SAVEDATA"}]))
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.home.join(file)).ok()
    }

    fn robins(&self, file: &str) -> PathBuf {
        self.data.join("emu/profile-saves/b2").join(file)
    }

    /// The emulator as its owner left it, and nothing to remember.
    fn check_given_back(&self, when: &str) {
        assert_eq!(self.read("emu/emu.ini").as_deref(), Some(INI), "{when}");
        assert!(!files::is_link(&self.home.join("PSP/SAVEDATA")), "{when}");
        assert_eq!(self.read("PSP/SAVEDATA/save").as_deref(), Some("owner"), "{when}");
        assert!(!self.home.join("PSP/SAVEDATA.gamecore-primary").exists(), "{when}");
        assert!(known(&self.app.profiles.placed).unwrap().is_empty(), "{when}");
        assert!(known(&self.app.profiles.own_values).unwrap().is_empty(), "{when}");
    }

    fn check_placed(&self) {
        let cards = files::path_for_emulator(&self.robins("psp"));
        assert_eq!(self.read("emu/emu.ini").unwrap(), INI.replace("/owner", &format!("{cards}/cards")));
        assert!(self.robins("psp/cards").is_dir());
        assert_eq!(files::link_target(&self.home.join("PSP/SAVEDATA")).unwrap(), self.robins("psp/SAVEDATA"));
    }
}

fn robin() -> Profile {
    Profile { id: ProfileId::parse("b2").unwrap(), primary: false, ..Profile::first().unwrap() }
}

fn port(saves: PathBuf) -> LaunchPlan {
    let script = PortScript { path: "/ports/Uncharted.sh".into(), sha256: None, saves: vec![saves] };
    LaunchPlan { kind: PlanKind::Port, port: Some(script), ..plan("PS4", "Uncharted.sh", None) }
}

// spec 04 R31
#[test]
fn the_first_profile_changes_nothing_on_the_disk() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    assert!(place(&pc.app, RunId(1), &pc.usual(), &Profile::first().unwrap()).unwrap().is_empty());
    release(&pc.app, RunId(1)).unwrap();
    pc.check_given_back("he played");
    assert!(!pc.data.join("emu/profile-saves").exists());
}

// spec 04 R31, R40
#[test]
fn another_profile_plays_in_its_own_folder_and_the_emulator_gets_its_own_back() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    place(&pc.app, RunId(1), &pc.usual(), &robin()).unwrap();
    pc.check_placed();
    assert_eq!(fs::read(pc.robins("psp/Dr. Comet.srm")).unwrap(), b"", "or it reads the first one's");
    fs::write(pc.robins("psp/Dr. Comet.srm"), "robin").unwrap();
    fs::write(pc.home.join("PSP/SAVEDATA/save"), "robin").unwrap();
    release(&pc.app, RunId(1)).unwrap();
    pc.check_given_back("he left");

    place(&pc.app, RunId(2), &pc.usual(), &robin()).unwrap();
    assert_eq!(pc.read("PSP/SAVEDATA/save").as_deref(), Some("robin"));
    assert_eq!(fs::read(pc.robins("psp/Dr. Comet.srm")).unwrap(), b"robin");
    // The game ended without its server: the first profile plays next.
    place(&pc.app, RunId(3), &pc.usual(), &Profile::first().unwrap()).unwrap();
    pc.check_given_back("the first one plays");
}

// spec 04 R33
#[test]
fn the_late_end_of_a_game_leaves_the_next_one_its_saves() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    place(&pc.app, RunId(1), &pc.usual(), &robin()).unwrap();
    place(&pc.app, RunId(2), &pc.usual(), &robin()).unwrap();
    release(&pc.app, RunId(1)).unwrap();
    pc.check_placed();
    release(&pc.app, RunId(1)).unwrap();
    pc.check_placed();
    release(&pc.app, RunId(2)).unwrap();
    pc.check_given_back("both ended");
}

// spec 04 R32
#[tokio::test]
async fn a_failed_placement_refuses_the_launch_and_leaves_nothing_placed() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let owner = people::active(&pc.app).unwrap();
    let name = people::Edit { name: Some("Maple".into()), ..Default::default() };
    people::update(&pc.app, owner.id.as_str(), name).unwrap();
    let second = people::create(&pc.app, "Robin", None, None).unwrap();
    people::switch(&pc.app, second.id.as_str(), Default::default()).unwrap();

    // Nobody can tell whose saves are in which: the second folder fails, after an option and a folder.
    for name in ["old/SAVE", "old/SAVE.gamecore-primary"] {
        fs::create_dir_all(pc.home.join(name)).unwrap();
    }
    let plan = pc.game(json!([{"path": "@HOME@/PSP/SAVEDATA"}, {"path": "@HOME@/old/SAVE"}]));
    let refused = place_saves(&pc.app, RunId(1), &plan).await.unwrap_err();
    assert_eq!(refused.words(), NOT_PLACED);
    assert!(matches!(refused, Error::Refused { status, .. } if status.as_u16() == 500));
    release_saves(&pc.app, RunId(9)).await.unwrap_err();
    assert_eq!(pc.read("emu/emu.ini").as_deref(), Some(INI));
    assert_eq!(pc.read("PSP/SAVEDATA/save").as_deref(), Some("owner"));

    // Sorted out by hand: the next end of any game finishes the work.
    fs::remove_dir(pc.home.join("old/SAVE.gamecore-primary")).unwrap();
    release_saves(&pc.app, RunId(9)).await.unwrap();
    pc.check_given_back("it was sorted out");
    assert_eq!(place_saves(&pc.app, RunId(2), &plan).await.unwrap().env, []);
    release_saves(&pc.app, RunId(2)).await.unwrap();
    pc.check_given_back("it worked");
}

// The refused launch gave the saves back while the late worker still placed them (X2).
#[tokio::test]
async fn a_release_waits_for_a_placement_that_is_late() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let late = lock(&pc.app).await.unwrap();
    let app = pc.app.clone();
    let released = tokio::spawn(async move { release_saves(&app, RunId(1)).await });
    tokio::task::yield_now().await;
    place(&pc.app, RunId(1), &pc.usual(), &robin()).unwrap();
    pc.check_placed();
    drop(late);
    released.await.unwrap().unwrap();
    pc.check_given_back("the late one is undone");
}

// A pad that connects writes the same file: the second of two writers would bring back what the first read.
#[test]
fn the_emulator_s_file_is_not_touched_while_a_pad_is_written() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let of_pad = packs::settings_alone(&pc.app);
    std::thread::scope(|scope| {
        let placing = scope.spawn(|| place(&pc.app, RunId(1), &pc.usual(), &robin()).map(drop));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(pc.read("emu/emu.ini").as_deref(), Some(INI));
        // What the pad writes meanwhile is kept.
        fs::write(pc.home.join("emu/emu.ini"), format!("{INI}pad = 1\n")).unwrap();
        drop(of_pad);
        placing.join().unwrap().unwrap();
    });
    assert!(pc.read("emu/emu.ini").unwrap().ends_with("cards\npad = 1\n"));
    release(&pc.app, RunId(1)).unwrap();
    assert_eq!(pc.read("emu/emu.ini").unwrap(), format!("{INI}pad = 1\n"));
}

// spec 04 R31; the text of a pack is checked as it is read, and a link only shows here
#[test]
fn saves_are_not_placed_through_a_link_that_leaves_the_player_s_folders() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let outside = tempfile::tempdir().unwrap();
    fs::rename(pc.home.join("PSP"), outside.path().join("PSP")).unwrap();
    files::link_dir(&pc.home.join("PSP"), &outside.path().join("PSP")).unwrap();
    assert!(place(&pc.app, RunId(1), &pc.usual(), &robin()).is_err());
    assert_eq!(fs::read_to_string(outside.path().join("PSP/SAVEDATA/save")).unwrap(), "owner");
    assert!(known(&pc.app.profiles.placed).unwrap().is_empty());
}

// spec 04 R34
#[test]
fn an_optional_layout_is_skipped_but_one_must_apply() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let of = |dirs| {
        let pack = json!({"id": "gc", "kind": "emulator", "label": "GC", "platform": "GC", "color": "#00439c",
            "config": {"dest": "@HOME@/emu"}, "profileSaves": {"dirs": dirs}});
        plan("gc", "a.iso", Some(Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap())))
    };
    let new = json!({"path": "@HOME@/new/deep/SAVE", "optional": true});
    let known = json!({"path": "@HOME@/PSP/SAVEDATA", "as": "cards", "optional": true});
    place(&pc.app, RunId(1), &of(json!([new, known])), &robin()).unwrap();
    assert_eq!(files::link_target(&pc.home.join("PSP/SAVEDATA")).unwrap(), pc.robins("gc/cards"));
    assert!(!pc.home.join("new").exists());
    release(&pc.app, RunId(1)).unwrap();
    pc.check_given_back("it ended");
    let refused = place(&pc.app, RunId(2), &of(json!([new])), &robin()).unwrap_err();
    assert!(refused.words().contains("start it once"));
}

// spec 04 R41
#[test]
fn a_port_gets_its_folder_and_never_touches_an_emulator() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let saves = pc.home.join("PSP/SAVEDATA");
    let env = place(&pc.app, RunId(1), &port(saves.clone()), &robin()).unwrap();
    let own = pc.robins("ps4/ports/Uncharted");
    assert_eq!((env.len(), env[0].0.as_str(), Path::new(&env[0].1)), (1, "GAMECORE_SAVES_DIR", &*own));
    assert!(own.is_dir());
    let target = files::link_target(&saves).unwrap();
    assert_eq!(target.parent(), Some(pc.robins("ps4/ports").as_path()));
    assert_eq!(pc.read("emu/emu.ini").as_deref(), Some(INI));
    // Another port of the same folder starts before the end of the first is seen.
    place(&pc.app, RunId(2), &port(saves), &robin()).unwrap();
    release(&pc.app, RunId(1)).unwrap();
    assert!(files::is_link(&pc.home.join("PSP/SAVEDATA")));
    release(&pc.app, RunId(2)).unwrap();
    pc.check_given_back("both ended");
}

// spec 04 R41
#[test]
fn a_port_whose_saves_are_no_folder_yet_is_refused_before_anything_moves() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    for missing in ["PSP/NOTHING", "emu/emu.ini"] {
        let refused = place(&pc.app, RunId(1), &port(pc.home.join(missing)), &robin()).unwrap_err();
        assert!(refused.words().contains("is not a folder yet"));
        pc.check_given_back("refused");
        assert!(place(&pc.app, RunId(1), &port(pc.home.join(missing)), &Profile::first().unwrap()).is_ok());
    }
}

#[test]
fn an_application_and_a_console_without_separate_saves_place_nothing() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let app = LaunchPlan { kind: PlanKind::App, ..pc.usual() };
    for plan in [app, plan("nes", "a.nes", None)] {
        assert!(place(&pc.app, RunId(1), &plan, &robin()).unwrap().is_empty());
        pc.check_given_back("nothing was placed");
    }
}

// A game started inside the settings window saved as the first profile (X4).
#[test]
fn the_settings_window_has_the_saves_of_who_plays() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    let window = LaunchPlan { kind: PlanKind::Settings, rom: None, ..pc.usual() };
    place(&pc.app, RunId(1), &window, &robin()).unwrap();
    pc.check_placed();
    assert!(!pc.robins("psp/Dr. Comet.srm").exists(), "there is no game");
}

// spec 04 R42; the Python edition leaves the last profile's places until that emulator starts again (X3)
#[test]
fn a_new_server_gives_back_all_but_the_game_that_still_runs() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    place(&pc.app, RunId(7), &pc.usual(), &robin()).unwrap();

    // Without the pack nor the permission of the port: the ledger is enough.
    let next = Pc::new(app_in(server.folder.path()));
    let row = SessionRow {
        game: pc.usual().game,
        rom_path: String::new(),
        session: RunId(1),
        state: SessionState::Foreground,
        kind: SessionKind::Game,
    };
    keep_only(&next.app, |games| found_again(games, std::slice::from_ref(&row))).unwrap();
    pc.check_placed();
    release(&next.app, RunId(7)).unwrap();
    pc.check_placed();
    release(&next.app, RunId(1)).unwrap();
    next.check_given_back("the adopted game ended");
}

#[test]
fn an_unplugged_disk_is_not_made_anew() {
    let server = TestServer::start();
    let pc = Pc::with_saves(&server);
    fs::remove_dir_all(&pc.data).unwrap();
    assert!(place(&pc.app, RunId(1), &pc.usual(), &robin()).is_err());
    assert!(!pc.data.exists());
    assert_eq!(pc.read("emu/emu.ini").as_deref(), Some(INI));
}

/// Another server on the same folder.
fn app_in(folder: &Path) -> App {
    let place = |name: &str| folder.join(name);
    let roots = platform::roots::Roots {
        root: place("program"),
        data: place("data"),
        state: place("state"),
        home: place("home"),
    };
    let machine = platform::fake(&roots.data, Os::Linux);
    App::new(roots, Config::from(|_| None, "v1.2.3"), machine)
}

const VICTIM: &str = "GAMECORE_TEST_VICTIM";

/// Not a test of its own: the process the next one cuts, in the middle of a game of Robin.
#[test]
fn victim() {
    let Some(folder) = env::var_os(VICTIM) else { return };
    let pc = Pc::new(app_in(Path::new(&folder)));
    place(&pc.app, RunId(1), &pc.usual(), &robin()).unwrap();
    fs::write(pc.home.join("PSP/SAVEDATA/save"), "robin").unwrap();
    release(&pc.app, RunId(1)).unwrap();
}

/// The cut is a real end of a real process, at every step of a placement and of its undo.
#[tokio::test]
async fn a_power_cut_loses_no_save_at_any_point() {
    for (point, is_played) in [
        ("write:written", false),
        ("saves:ledger written", false),
        ("saves:own values kept", false),
        ("saves:options written", false),
        ("saves:folder put aside", false),
        ("saves:folder linked", false),
        ("saves:options back", true),
        ("saves:own values forgotten", true),
        ("saves:link removed", true),
        ("saves:folder back", true),
        ("saves:ledger forgotten", true),
    ] {
        for is_played_again in [false, true] {
            let server = TestServer::start();
            let pc = Pc::with_saves(&server);
            let ended = Command::new(env::current_exe().unwrap())
                .args(["--exact", "profiles::placement::tests::victim"])
                .env(VICTIM, server.folder.path())
                .env("GAMECORE_CRASH_AT", point)
                .output()
                .unwrap();
            assert_eq!(ended.status.code(), Some(99), "the point {point:?} was not met");
            let robins = || fs::read_to_string(pc.robins("psp/SAVEDATA/save")).ok();
            assert_eq!(robins().is_some(), is_played, "{point}");
            if is_played_again {
                place(&pc.app, RunId(2), &pc.usual(), &robin()).unwrap();
                pc.check_placed();
                fs::write(pc.home.join("PSP/SAVEDATA/save"), "robin").unwrap();
            }
            release_leftovers(&pc.app).await.unwrap();
            pc.check_given_back(point);
            let saved = (is_played || is_played_again).then_some("robin");
            assert_eq!(robins().as_deref(), saved, "{point}");
        }
    }
}

#[tokio::test]
async fn what_a_cut_left_of_a_file_being_written_goes() {
    let server = TestServer::start();
    let (saves, profiles) = (server.app.paths.profile_saves(), server.app.paths.profiles());
    let left = [saves.join(".1-1.gamecore-tmp"), profiles.join(".1-1.gamecore-tmp")];
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    for left in &left {
        fs::create_dir_all(left.parent().unwrap()).unwrap();
        fs::File::create(left).unwrap().set_modified(long_ago).unwrap();
    }
    release_leftovers(&server.app).await.unwrap();
    assert!(left.iter().all(|left| !left.exists()));
}
