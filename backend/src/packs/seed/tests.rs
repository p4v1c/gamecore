use platform::Os;
use serde_json::json;

use super::{
    super::testing::{console, id, shipped, write_local},
    *,
};
use crate::server::testing::TestServer;

/// A pack `x` of the owner with these settings files, and where they go.
fn with_seed(system: Os, files: &[(&str, &[u8])]) -> (TestServer, PathBuf) {
    let server = TestServer::on(system);
    let (dest, place) = match system {
        Os::Linux => ("@HOME@/.config/x", server.app.paths.roots().home.join(".config/x")),
        Os::Windows => ("@EMULATORS@/x", server.app.paths.emulators().join("x")),
    };
    let folder = write_local(&server, "x", &console("x", json!({"config": {"dest": dest}})));
    for (name, bytes) in files {
        let path = folder.join("seed").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    (server, place)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_settings_of_the_system_are_written_with_its_folders() {
    let files: [(&str, &[u8]); 6] = [
        ("a.ini", b"dir = @GAMECORE_DATA@/x\nmail = a@B.c @UNKNOWN@"),
        ("sub/b.json", br#"{"dir": "@GAMECORE_DATA@"}"#),
        ("sub/p.db", b"@GAMECORE_DATA@"),
        ("latin.txt", b"\xe9 @GAMECORE_DATA@"),
        ("linux/a.ini", b"linux"),
        ("windows/only.txt", b"windows"),
    ];
    for system in [Os::Linux, Os::Windows] {
        let (server, folder) = with_seed(system, &files);
        write_seed(&server.app, &id("x"), &[]).unwrap();
        let read = |name: &str| fs::read(folder.join(name)).unwrap();
        let data = server.app.paths.roots().data.to_string_lossy().into_owned();
        assert_eq!(read("sub/b.json"), format!(r#"{{"dir": {}}}"#, json!(data)).as_bytes());
        assert_eq!(read("sub/p.db"), b"@GAMECORE_DATA@");
        assert_eq!(read("latin.txt"), b"\xe9 @GAMECORE_DATA@");
        if system == Os::Linux {
            assert_eq!(read("a.ini"), b"linux");
            assert_eq!(names(&folder), ["a.ini", "latin.txt", "sub"]);
        } else {
            // Emulators read a backslash as an escape.
            let data = data.replace('\\', "/");
            assert_eq!(read("a.ini"), format!("dir = {data}/x\nmail = a@B.c @UNKNOWN@").as_bytes());
            assert_eq!(read("only.txt"), b"windows");
        }
    }
}

#[test]
fn what_the_player_had_is_kept_beside_once() {
    let (server, folder) = with_seed(Os::Linux, &[("a.ini", b"ours"), ("b.ini", b"ours")]);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.ini"), "the player's").unwrap();
    fs::write(folder.join("b.ini"), "ours").unwrap();
    fs::write(folder.join("a.ini.gamecore-staged"), "half").unwrap();
    write_seed(&server.app, &id("x"), &[]).unwrap();
    assert_eq!(names(&folder), ["a.ini", "a.ini.bak-preinstall", "b.ini"]);
    assert_eq!(fs::read_to_string(folder.join("a.ini")).unwrap(), "ours");

    fs::write(folder.join("a.ini"), "changed later").unwrap();
    write_seed(&server.app, &id("x"), &[]).unwrap();
    assert_eq!(fs::read_to_string(folder.join("a.ini.bak-preinstall")).unwrap(), "the player's");
}

#[test]
fn an_install_leaves_the_settings_that_were_there() {
    let (server, folder) = with_seed(Os::Windows, &[("a.ini", b"ours"), ("b.ini", b"ours")]);
    assert!(seed_files_present(&server.app, &id("x")).unwrap().is_empty());
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.ini"), "the player's").unwrap();
    let there = seed_files_present(&server.app, &id("x")).unwrap();
    assert_eq!(there, [PathBuf::from("a.ini")]);
    write_seed(&server.app, &id("x"), &there).unwrap();
    assert_eq!(fs::read_to_string(folder.join("a.ini")).unwrap(), "the player's");
    assert_eq!(names(&folder), ["a.ini", "b.ini"]);
}

// spec 07 R11, R22
#[test]
fn a_system_that_shares_an_emulator_brings_the_settings_of_its_owner() {
    let (server, folder) = with_seed(Os::Linux, &[("a.ini", b"ours")]);
    let guest = write_local(&server, "wii", &console("wii", json!({"sharesEmulator": "x"})));
    fs::create_dir(guest.join("seed")).unwrap();
    fs::write(guest.join("seed/other.ini"), "").unwrap();
    write_seed(&server.app, &id("wii"), &[]).unwrap();
    assert_eq!(names(&folder), ["a.ini"]);
}

#[test]
fn the_program_that_is_started_decides_where_the_settings_go() {
    let server = TestServer::start();
    let mut pack = console(
        "gba",
        json!({"config": {"dest": "@FLATPAK_CONFIG@/mgba", "nativeDest": "@HOME@/.config/mgba"},
        "install": {"provider": "flatpak", "appIds": ["io.mgba.mGBA"]}}),
    );
    pack["launch"] = json!({"path": "flatpak", "args": "run @APPID@",
        "preferIfPresent": {"path": "/bin/mgba-qt"}});
    write_local(&server, "gba", &pack);
    let home = server.app.paths.roots().home.clone();
    let folder = || {
        let pack = super::super::pack(&server.app, &id("gba")).unwrap();
        config_folder(&server.app, &pack).unwrap()
    };
    assert_eq!(folder(), home.join(".config/mgba"));
    server.pc().refuse("programs", true);
    assert_eq!(folder(), home.join(".var/app/io.mgba.mGBA/config/mgba"));
}

// spec 07 section 8: the resolved path was never looked at.
#[test]
fn a_link_does_not_lead_the_settings_out_of_the_player_s_folders() {
    let (server, folder) = with_seed(Os::Linux, &[("a.ini", b"ours")]);
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.parent().unwrap()).unwrap();
    platform::files::link_dir(&folder, outside.path()).unwrap();
    let refused = write_seed(&server.app, &id("x"), &[]).unwrap_err().words();
    assert!(refused.contains("outside the folders"), "{refused}");
    assert!(names(outside.path()).is_empty());
}

#[test]
fn a_link_does_not_lead_the_settings_where_the_system_runs_files() {
    for (system, real) in [(Os::Windows, "AppData/Roaming/Startup"), (Os::Linux, ".config/autostart")] {
        let server = TestServer::on(system);
        let home = server.app.paths.roots().home.clone();
        fs::create_dir_all(home.join(real)).unwrap();
        platform::files::link_dir(&home.join("plain"), &home.join(real)).unwrap();
        assert!(check_place(&server.app, &home.join("plain")).is_err());
        assert!(check_place(&server.app, &home.join("plain/x")).is_err());
        assert!(check_place(&server.app, &home.join(real).join("new/x")).is_err());
        assert!(check_place(&server.app, &home.join("new/x")).is_ok());
        assert!(check_place(&server.app, &home.join("new/../../..")).is_err());
    }
}

#[test]
fn the_copy_has_the_rights_of_the_original() {
    let folder = tempfile::tempdir().unwrap();
    for is_readonly in [true, false] {
        let file = folder.path().join(format!("{is_readonly}.ini"));
        fs::write(&file, "Token = secret").unwrap();
        let mut rights = fs::metadata(&file).unwrap().permissions();
        rights.set_readonly(is_readonly);
        fs::set_permissions(&file, rights.clone()).unwrap();
        backup::keep_first(&file, BACKUP, b"Token = secret").unwrap();
        assert_eq!(fs::metadata(backup::beside(&file, BACKUP)).unwrap().permissions(), rights);
    }
}

#[test]
fn the_shipped_settings_reach_their_place() {
    let server = shipped(Os::Linux);
    let home = server.app.paths.roots().home.clone();
    for pack in ["nes", "ppsspp"] {
        write_seed(&server.app, &id(pack), &[]).unwrap();
    }
    assert!(home.join(".config/gamecore-retroarch/nes.cfg").is_file());
    let ini = home.join(".var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SYSTEM/ppsspp.ini");
    let text = fs::read_to_string(ini).unwrap();
    assert!(text.contains(&format!("CurrentDirectory = {}", home.display())));

    let server = shipped(Os::Windows);
    for pack in ["nes", "ppsspp"] {
        write_seed(&server.app, &id(pack), &[]).unwrap();
    }
    let emulators = server.app.paths.emulators();
    assert!(emulators.join("retroarch/gamecore/nes.cfg").is_file());
    let settings = emulators.join("ppsspp/memstick/PSP/SYSTEM");
    assert_eq!(names(&settings), ["FailedGraphicsBackends.txt", "controls.ini", "ppsspp.ini"]);
    // Without its end of line, PPSSPP reads another word.
    assert_eq!(fs::read(settings.join("FailedGraphicsBackends.txt")).unwrap(), b"IGNORE");
    // One player, with whichever pad is held: on XInput they are the devices 20 to 23.
    let controls = fs::read_to_string(settings.join("controls.ini")).unwrap();
    for button in ["Up", "Cross", "Start", "L", "An.Up"] {
        let line = controls.lines().find(|line| line.starts_with(&format!("{button} = "))).unwrap();
        assert!((20..=23).all(|device| line.contains(&format!("{device}-"))), "{line}");
    }
}
