use std::{fs, path::PathBuf};

use platform::Os;
use serde_json::json;

use super::{
    super::{
        launch_plan, owner,
        testing::{console, id, shipped, write_local},
    },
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

/// Every tile a Python edition makes: its own builder wrote these files, from all its packs.
fn present_grid(system: Os) -> [Value; 2] {
    let text = match system {
        Os::Linux => include_str!("present/linux.json"),
        Os::Windows => include_str!("present/windows.json"),
    };
    let mut grid: Value = serde_json::from_str(text).unwrap();
    ["systems", "apps"].map(|name| grid[name].take())
}

const FILES: [&str; 2] = ["systems.json", "apps.json"];

/// What an update from a Python edition brings: the same tiles, each with what the player sees, and no
/// launcher left that needs a file of that edition.
#[test]
fn a_python_edition_keeps_every_tile_and_every_one_starts() {
    for system in [Os::Linux, Os::Windows] {
        let server = shipped(system);
        let former = present_grid(system);
        for (name, rows) in FILES.iter().zip(&former) {
            fs::write(config(&server, name), rows.to_string()).unwrap();
        }
        // On the invented PC `python3`, `bash` and `firefox` are there, as on a real one.
        let notes = merge_grid(&server.app).unwrap();
        assert!(notes.iter().all(|note| !note.ends_with(": added")), "{notes:?}");
        for (name, rows) in FILES.iter().zip(&former) {
            let written = read(&server, name);
            assert_eq!(rows.as_array().unwrap().len(), written.as_array().unwrap().len());
            for (before, after) in rows.as_array().unwrap().iter().zip(written.as_array().unwrap()) {
                let is_ports = after["portsOnly"] == true;
                for (key, value) in before.as_object().unwrap() {
                    let may_change = ["path", "args"].contains(&key.as_str())
                        || is_ports && ["extensions", "scanDirs", "fullscreen"].contains(&key.as_str());
                    assert!(may_change || after[key] == *value, "{system:?} {key}: {before}\n{after}");
                }
                let line = format!("{} {}", after["path"], after["args"]);
                for gone in [".py", ".sh", "python", "firefox", "/electron", "/opt/", "lib/duck"] {
                    let is_native = gone == "lib/duck" && after["id"] == "duckstation";
                    assert!(is_native || !line.contains(gone), "{system:?} {}: {line}", after["id"]);
                }
            }
        }
        assert!(merge_grid(&server.app).unwrap().is_empty(), "the second time changes nothing");

        for tile in tiles(&server.app).unwrap().iter().filter(|tile| !tile.ports_only) {
            // Two kinds are there without a word of ours: the owner's native programs, and the Xenia of the
            // Linux edition, which stays in `lib/xenia` with its saves.
            let pack = owner(&server.app, &id(tile.id.as_str())).unwrap();
            let native = pack.launch.as_ref().and_then(|launch| launch.prefer_if_present.as_ref());
            let is_own = native.is_some_and(|native| native.path == tile.path);
            if !is_own && !tile.args.contains("/lib/xenia/") {
                pretend_installed(&server.app, &pack.id);
            }
            // By its own installer, in the place it has always had.
            if (system, tile.id.as_str()) == (Os::Windows, "stremio") {
                let program = server.app.paths.emulators().join("stremio/stremio-shell-ng.exe");
                fs::create_dir_all(program.parent().unwrap()).unwrap();
                fs::write(&program, "").unwrap();
            }
            let plan = launch_plan(&server.app, tile, None);
            assert!(plan.is_ok(), "{system:?} {}: {}", tile.id, plan.unwrap_err().words());
        }

        // A fresh install writes the very same rows, but for that Xenia.
        let ids: Vec<PackId> = FILES
            .iter()
            .flat_map(|name| read(&server, name).as_array().unwrap().clone())
            .filter_map(|row| PackId::parse(row["id"].as_str().unwrap()))
            .collect();
        let kept = FILES.map(|name| read(&server, name));
        for name in FILES {
            fs::remove_file(config(&server, name)).unwrap();
        }
        add_tiles(&server.app, &ids).unwrap();
        for (name, kept) in FILES.iter().zip(kept) {
            // Nobody reads `usb` in a tile: a launch takes the words of the pack.
            let without_usb = |mut rows: Value| {
                rows.as_array_mut().unwrap().iter_mut().for_each(|row| row["usb"] = Value::Null);
                rows
            };
            let (fresh, kept) = (without_usb(read(&server, name)), without_usb(kept));
            for old in kept.as_array().unwrap() {
                let row = fresh.as_array().unwrap().iter().find(|row| row["id"] == old["id"]);
                let is_former = match old["id"].as_str().unwrap() {
                    "xenia" => system == Os::Linux,
                    // One tile for several consoles, until `gamecore split-systems` moves their games.
                    "dolphin" | "mgba" | "ryujinx" => row.is_none(),
                    _ => false,
                };
                assert!(is_former || row == Some(old), "{system:?} {row:?}\n{old}");
            }
        }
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
