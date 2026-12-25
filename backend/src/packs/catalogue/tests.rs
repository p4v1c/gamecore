use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::Os;
use serde_json::json;

use super::{
    super::testing::{console, id, shipped, write_local},
    *,
};
use crate::{emulators::testing::pretend_installed, server::testing::TestServer};

fn config(server: &TestServer, name: &str) -> PathBuf {
    server.app.paths.config_file(name)
}

fn read(server: &TestServer, name: &str) -> Value {
    serde_json::from_slice(&fs::read(config(server, name)).unwrap()).unwrap()
}

fn ids(server: &TestServer) -> Vec<String> {
    tiles(&server.app).unwrap().iter().map(|tile| tile.id.to_string()).collect()
}

/// GameCube and Wii on one emulator, and an application.
fn with_packs() -> TestServer {
    let server = TestServer::start();
    let install = json!({"provider": "flatpak", "appIds": ["org.dolphin.Emu"]});
    write_local(&server, "gamecube", &console("gamecube", json!({"install": install, "order": 1})));
    write_local(&server, "wii", &console("wii", json!({"install": install, "sharesEmulator": "gamecube"})));
    write_local(
        &server,
        "tube",
        &json!({"id": "tube", "kind": "app", "label": "Tube", "platform": "App", "color": "#ff0000",
            "launch": {"path": "/bin/tube"}}),
    );
    pretend_installed(&server.app, &id("gamecube"));
    server
}

// spec 07 R20
#[test]
fn a_new_pc_gets_its_grid_in_the_player_s_folder() {
    let server = with_packs();
    assert!(tiles(&server.app).unwrap().is_empty());
    let notes = merge_grid(&server.app).unwrap();
    assert_eq!(notes, ["gamecube: added", "wii: added", "tube: added"]);
    assert_eq!(ids(&server), ["gamecube", "wii", "tube"]);
    assert!(fs::read_to_string(config(&server, "systems.json")).unwrap().ends_with("]\n"));
    assert_eq!(read(&server, "apps.json")[0]["id"], "tube");
    assert!(!config(&server, "systems.json.bak-merge").exists());
}

// spec 07 R16
#[test]
fn a_malformed_grid_is_never_written_over_and_a_good_one_is_copied_first() {
    let server = with_packs();
    let path = config(&server, "systems.json");
    for broken in ["[{ not json", r#"{"id": "nes"}"#] {
        fs::write(&path, broken).unwrap();
        let notes = merge_grid(&server.app).unwrap();
        assert!(notes[0].starts_with("Failed to load systems.json") && notes[0].ends_with("left untouched"));
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        assert!(tiles(&server.app).unwrap_err().words().contains("systems.json"));
        assert!(
            add_tiles(&server.app, &[id("wii")]).is_err() && remove_tiles(&server.app, &[id("wii")]).is_err()
        );
        assert!(!config(&server, "catalog-removed.json").exists());
    }

    let original = r#"[{"id":"mine","label":"é"}]"#;
    fs::write(&path, original).unwrap();
    merge_grid(&server.app).unwrap();
    assert_eq!(fs::read_to_string(config(&server, "systems.json.bak-merge")).unwrap(), original);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("[\n  {\n    \"id\": \"mine\",\n    \"label\": \"é\"\n  },\n"), "{written}");
    assert!(merge_grid(&server.app).unwrap().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
}

// spec 07 R19
#[test]
fn a_removed_tile_stays_off_until_it_is_asked_for() {
    let server = with_packs();
    merge_grid(&server.app).unwrap();
    remove_tiles(&server.app, &[id("wii"), id("tube")]).unwrap();
    assert_eq!(read(&server, "catalog-removed.json"), json!(["tube", "wii"]));
    assert!(merge_grid(&server.app).unwrap().is_empty());
    assert_eq!(ids(&server), ["gamecube"]);
    let listed = every_pack(&server.app).unwrap();
    let removed: Vec<_> = listed.iter().map(|it| (it.pack.id.as_str(), it.is_removed)).collect();
    assert_eq!(removed, [("gamecube", false), ("tube", true), ("wii", true)]);

    assert_eq!(add_tiles(&server.app, &[id("tube")]).unwrap(), ["tube: added"]);
    assert_eq!(ids(&server), ["gamecube", "tube"]);
    assert_eq!(read(&server, "catalog-removed.json"), json!(["wii"]));
}

#[test]
fn nothing_comes_back_when_the_list_of_removed_tiles_cannot_be_read() {
    let server = with_packs();
    fs::write(config(&server, "catalog-removed.json"), "[").unwrap();
    let notes = merge_grid(&server.app).unwrap();
    assert!(notes.len() == 1 && notes[0].starts_with("catalog-removed.json unreadable"), "{notes:?}");
    assert!(ids(&server).is_empty());
}

// spec 07 R22
#[test]
fn an_emulator_that_came_with_another_system_gets_no_tile() {
    for (asked, other) in [("wii", "gamecube"), ("gamecube", "wii")] {
        let server = with_packs();
        assert_eq!(add_tiles(&server.app, &[id(asked)]).unwrap(), [format!("{asked}: added")]);
        assert_eq!(read(&server, "catalog-removed.json"), json!([other]));
        merge_grid(&server.app).unwrap();
        assert_eq!(ids(&server), [asked, "tube"]);
    }
}

#[test]
fn an_application_nobody_can_check_is_not_offered_again_on_windows() {
    let server = TestServer::on(Os::Windows);
    let app = json!({"id": "tube", "kind": "app", "label": "Tube", "platform": "App", "color": "#ff0000",
        "windows": true, "launch": {"path": "x"}});
    write_local(&server, "tube", &app);
    assert_eq!(merge_grid(&server.app).unwrap(), ["tube: not added — its emulator is not installed"]);
    assert!(!config(&server, "apps.json").exists());
    assert_eq!(add_tiles(&server.app, &[id("tube")]).unwrap(), ["tube: added"]);
}

#[test]
fn a_launcher_of_the_grid_is_read_without_its_tokens() {
    let server = TestServer::start();
    let row = json!([{"id": "a", "path": "@GAMECORE_PATH@/x", "args": "'@HOME@/y' @APPID@"}, {"no": "id"}]);
    fs::write(config(&server, "systems.json"), row.to_string()).unwrap();
    let tiles = tiles(&server.app).unwrap();
    let roots = server.app.paths.roots();
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].path, format!("{}/x", roots.root.display()));
    assert_eq!(tiles[0].args, format!("'{}/y' @APPID@", roots.home.display()));
}

// spec 07 R25
#[test]
fn the_logo_a_tile_names_is_the_one_of_its_pack() {
    let server = shipped(Os::Linux);
    merge_grid(&server.app).unwrap();
    for tile in tiles(&server.app).unwrap().iter() {
        let pack = id(tile.id.as_str());
        assert_eq!(tile.icon_path, format!("assets/logos/{pack}.png"));
    }
    write_local(&server, "bare", &console("bare", json!({})));
    let vector = write_local(&server, "vector", &console("vector", json!({})));
    fs::write(vector.join("logo.svg"), "").unwrap();
    for listed in every_pack(&server.app).unwrap() {
        let id = listed.pack.id.as_str();
        assert_eq!(listed.logo, (id != "bare").then(|| format!("assets/logos/{id}.png")), "{id}");
    }
}

/// The rows both Python editions ship, with the launcher of each.
fn old_grid(system: Os) -> Value {
    let (python, script, folder, core, psp) = match system {
        Os::Linux => (
            "/usr/bin/python3",
            "'@GAMECORE_PATH@/scripts/gamecore-retroarch-launch.py' --config '@HOME@/.config/gamecore-retroarch/nes.cfg'",
            "--core /usr/lib/libretro/mesen_libretro.so --",
            "/usr/lib/libretro/mesen_libretro.so",
            ("flatpak", "run @APPID@ -f"),
        ),
        Os::Windows => (
            "@GAMECORE_PATH@/python/tools/python.exe",
            r#""@GAMECORE_PATH@/scripts/gamecore-retroarch-launch.py" --config "@EMULATORS@/retroarch/gamecore/nes.cfg""#,
            r#"--core "@EMULATORS@/retroarch/cores/mesen_libretro.dll" --"#,
            "@EMULATORS@/retroarch/cores/mesen_libretro.dll",
            ("@EMULATORS@/ppsspp/PPSSPPWindows64.exe", "--fullscreen --pause-menu-exit"),
        ),
    };
    assert!(folder.contains(core));
    json!([
        {"id": "ppsspp", "type": "emulator", "label": "PlayStation Portable", "platform": "PSP",
            "color": "#1e64ff", "iconPath": "assets/logos/ppsspp.png", "path": psp.0, "args": psp.1,
            "romsPath": "emu/ppsspp/", "extensions": ["*.iso", "*.cso", "*.pbp", "*.zip"],
            "libretroSystems": ["Sony - PlayStation Portable"]},
        {"id": "nes", "type": "emulator", "label": "Nintendo Entertainment System", "platform": "NES",
            "color": "#d32f2f", "iconPath": "assets/logos/nes.png", "path": python,
            "args": format!("{script} {folder}"), "romsPath": "emu/nes/",
            "extensions": ["*.nes", "*.unf", "*.unif"],
            "libretroSystems": ["Nintendo - Nintendo Entertainment System"]},
    ])
}

#[test]
fn the_grid_of_the_present_editions_changes_only_by_how_retroarch_starts() {
    for system in [Os::Linux, Os::Windows] {
        let server = shipped(system);
        let mut expected = old_grid(system);
        fs::write(config(&server, "systems.json"), expected.to_string()).unwrap();
        // Native ports need no emulator: each update adds the tile, but to who took it off.
        fs::write(config(&server, "catalog-removed.json"), r#"["shadps4", "switch2"]"#).unwrap();
        // Else the invented PC has every program of `/usr/bin`, and with them the consoles that prefer one.
        server.pc().refuse("programs", true);
        let notes = merge_grid(&server.app).unwrap();
        server.pc().refuse("programs", false);
        let (updated, others): (Vec<_>, Vec<_>) = notes.iter().partition(|note| note.starts_with("nes: "));
        assert!(updated.len() == 1 && updated[0].starts_with("nes: launcher updated"), "{notes:?}");
        // Those that need no program are new to this grid.
        let is_known = |note: &String| {
            note.ends_with("not added — its emulator is not installed")
                || ["youtube: added", "twitch: added", "browser: added"].contains(&note.as_str())
        };
        assert!(others.iter().all(|note| is_known(note)), "{notes:?}");
        let mut written = read(&server, "systems.json");
        written.as_array_mut().unwrap().truncate(2);
        let nes = &written[1];
        assert!(Path::new(nes["path"].as_str().unwrap()).file_stem().is_some_and(|name| name == "retroarch"));
        assert!(nes["args"].as_str().unwrap().contains("mesen_libretro."));
        (expected[1]["path"], expected[1]["args"]) = (nes["path"].clone(), nes["args"].clone());
        assert_eq!(written, expected);

        // A fresh install writes the very same rows.
        fs::remove_file(config(&server, "systems.json")).unwrap();
        add_tiles(&server.app, &[id("nes"), id("ppsspp")]).unwrap();
        assert_eq!(fs::read_to_string(config(&server, "systems.json")).unwrap(), format!("{expected:#}\n"));
    }
}

/// An old pack has no blocks, and the owner's folder may have moved to another PC.
#[test]
fn a_pack_installed_by_the_other_system_makes_no_tile() {
    for (system, is_there) in [(Os::Linux, true), (Os::Windows, false)] {
        let server = TestServer::on(system);
        let install = json!({"provider": "flatpak", "appIds": ["org.example.X"]});
        write_local(&server, "x", &console("x", json!({"windows": null, "install": install})));
        if is_there {
            pretend_installed(&server.app, &id("x"));
        }
        merge_grid(&server.app).unwrap();
        assert_eq!(tiles(&server.app).unwrap().iter().any(|tile| tile.id.as_str() == "x"), is_there);
    }
}
