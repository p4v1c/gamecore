//! What each command leaves on the PC, and the lines it is read by. With a catalogue made up here, and the
//! internet of `Pretended`.

use std::{fs, path::PathBuf};

use platform::Os;

use super::*;
use crate::{
    emulators::{archive::tests::zip_of, store::Store},
    server::testing::TestServer,
};

struct Console {
    server: TestServer,
}

fn pc() -> Console {
    pc_with(TestServer::on(Os::Windows))
}

fn pc_with(server: TestServer) -> Console {
    let pc = Console { server };
    for (order, (id, folder, more)) in [
        ("cube", "dolphin", json!({})),
        ("wii", "dolphin", json!({"sharesEmulator": "cube"})),
        ("ps2", "pcsx2", json!({})),
        ("ds", "melonds", json!({})),
        ("ps4", "", json!({"portsOnly": true, "launch": null})),
        ("tv", "", json!({"kind": "app", "roms": null, "perGame": null})),
        ("dolphin", "dolphin", json!({"supersededBy": ["cube", "wii"]})),
    ]
    .into_iter()
    .enumerate()
    {
        pc.write_pack(order, id, folder, more);
    }
    for folder in ["dolphin", "pcsx2", "melonds"] {
        pc.publish(folder, "1.0", &[(&format!("{folder}.exe"), "1")]);
    }
    pc
}

impl Console {
    fn write_pack(&self, order: usize, id: &str, folder: &str, more: Value) {
        let mut pack = json!({"id": id, "kind": "emulator", "label": id.to_uppercase(), "platform": id,
            "color": "#000000", "order": order, "windows": {},
            "launch": {"path": format!("@EMULATORS@/{folder}/{folder}.exe")},
            "roms": {"dir": format!("emu/{id}"), "extensions": []},
            "perGame": {"supported": false, "why": "Nobody tried."}});
        let fields = pack.as_object_mut().unwrap();
        if folder.is_empty() {
            fields.insert("launch".into(), json!({"path": "@GAMECORE_PATH@/tv.exe"}));
        } else {
            fields.insert(
                "install".into(),
                json!({"provider": "github", "repo": format!("a/{folder}"), "asset": "*.zip",
                    "version": "latest", "dir": folder, "entry": format!("{folder}.exe")}),
            );
            fields.insert("config".into(), json!({"dest": format!("@EMULATORS@/{folder}/user")}));
        }
        for (key, value) in more.as_object().unwrap() {
            if value.is_null() {
                fields.shift_remove(key);
            } else {
                fields.insert(key.clone(), value.clone());
            }
        }
        let home = self.server.app.paths.shipped_packs().join(id);
        let seed = home.join("seed/windows");
        fs::create_dir_all(&seed).unwrap();
        fs::write(home.join("pack.json"), pack.to_string()).unwrap();
        if ["cube", "ps2"].contains(&id) {
            fs::write(seed.join("emu.ini"), "ours").unwrap();
        } else {
            fs::remove_dir_all(home.join("seed")).unwrap();
        }
    }

    fn publish(&self, folder: &str, version: &str, files: &[(&str, &str)]) {
        let url = format!("https://github.com/a/{folder}/releases/download/{version}/{folder}-{version}.zip");
        let release = json!({"tag_name": version, "assets": [{"name": format!("{folder}-{version}.zip"),
            "size": 1, "digest": null, "created_at": version, "browser_download_url": url}]});
        let web = &self.server.app.emulators.web;
        let api = format!("https://api.github.com/repos/a/{folder}/releases/latest");
        web.tell(&api, vec![Ok(release.to_string().into())]);
        web.tell(&url, vec![Ok(zip_of(files))]);
    }

    fn unpublish(&self, folder: &str) {
        let api = format!("https://api.github.com/repos/a/{folder}/releases/latest");
        self.server.app.emulators.web.tell(&api, vec![Err(0)]);
    }

    /// Whether it worked, and its lines without their prefix.
    fn run(&self, words: &str) -> (bool, Vec<String>) {
        let args: Vec<String> = words.split(' ').map(str::to_owned).collect();
        let mut lines = Vec::new();
        let is_done = run(&self.server.app, &args, &mut |line| {
            lines.push(line.strip_prefix("[gamecore-emu] ").unwrap_or(line).to_owned());
        });
        (is_done.unwrap(), lines)
    }

    fn refusal(&self, words: &str) -> String {
        let args: Vec<String> = words.split(' ').map(str::to_owned).collect();
        run(&self.server.app, &args, &mut |line| panic!("{line}")).unwrap_err()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.server.app.paths.emulators().join(name)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }

    fn tiles(&self) -> Vec<String> {
        packs::tiles(&self.server.app).unwrap().iter().map(|tile| tile.id.to_string()).collect()
    }

    fn row(&self, id: &str) -> commands::Row {
        commands::list(&self.server.app).unwrap().into_iter().find(|row| row.id.as_str() == id).unwrap()
    }
}

// ── install ──

#[test]
fn an_install_brings_the_program_its_settings_and_its_tile() {
    let pc = pc();
    let (is_done, lines) = pc.run("install ps2");
    assert!(is_done, "{lines:?}");
    assert_eq!(
        (lines[0].as_str(), lines.last().unwrap().as_str()),
        ("installing PS2 (1/1)", "  OK ps2 1.0 installed")
    );
    assert_eq!((pc.text("pcsx2/pcsx2.exe"), pc.text("pcsx2/user/emu.ini")), ("1".into(), "ours".into()));
    assert!(pc.tiles().contains(&"ps2".to_owned()));
    assert!(pc.server.app.paths.roms().join("ps2").is_dir(), "where the games go");
}

#[test]
fn wii_alone_gets_the_settings_its_emulator_has_in_the_pack_of_gamecube() {
    let pc = pc();
    assert!(pc.run("install wii").0);
    assert_eq!(pc.text("dolphin/user/emu.ini"), "ours");
    assert!(!pc.tiles().contains(&"cube".to_owned()), "nobody asked for it");
}

// spec 07 R45
#[test]
fn a_second_install_keeps_the_players_settings_and_downloads_nothing() {
    let pc = pc();
    pc.run("install all");
    fs::write(pc.file("pcsx2/user/emu.ini"), "mine").unwrap();
    pc.server.app.emulators.web.asked();
    let tiles = pc.tiles();
    assert!(pc.run("install all").0);
    assert_eq!(pc.tiles(), tiles);
    assert!(pc.server.app.emulators.web.asked().is_empty());
    assert_eq!(pc.text("pcsx2/user/emu.ini"), "mine");

    // The program alone is gone: its folder still holds the player's settings.
    pc.run("remove ps2 --files");
    assert!(!pc.file("pcsx2/pcsx2.exe").exists());
    pc.run("install ps2");
    assert_eq!((pc.text("pcsx2/pcsx2.exe"), pc.text("pcsx2/user/emu.ini")), ("1".into(), "mine".into()));
}

// spec 07 R40
#[test]
fn one_failure_does_not_stop_the_others() {
    let pc = pc();
    pc.unpublish("pcsx2");
    let (is_done, lines) = pc.run("install ds ps2 cube");
    assert!(!is_done);
    assert!(
        lines.iter().any(|line| line.starts_with("FAILED ps2: could not reach github.com.")),
        "{lines:?}"
    );
    let begun: Vec<_> = lines.iter().filter(|line| line.starts_with("installing")).collect();
    assert_eq!(begun, ["installing DS (1/3)", "installing PS2 (2/3)", "installing CUBE (3/3)"]);
    let tiles = pc.tiles();
    assert!(tiles.contains(&"ds".into()) && tiles.contains(&"cube".into()) && !tiles.contains(&"ps2".into()));
}

// ── remove, update ──

#[test]
fn a_removed_tile_stays_off_and_the_program_stays_there() {
    let pc = pc();
    pc.run("install cube wii");
    fs::write(pc.file("dolphin/game.sav"), "mine").unwrap();
    assert!(pc.run("remove wii").0);
    assert!(!pc.tiles().contains(&"wii".to_owned()));
    assert!(pc.row("wii").is_removed && pc.row("wii").present == Some(true));

    let (_, lines) = pc.run("remove wii --files");
    assert_eq!(lines.last().unwrap(), "  OK wii: other systems need its program");
    assert!(pc.file("dolphin/dolphin.exe").exists());
    assert!(pc.run("remove all --files").0);
    assert!(!pc.file("dolphin/dolphin.exe").exists());
    assert_eq!(
        (pc.text("dolphin/game.sav"), pc.text("dolphin/user/emu.ini")),
        ("mine".into(), "ours".into())
    );
}

#[test]
fn an_update_goes_once_over_each_program_and_touches_no_settings() {
    let pc = pc();
    pc.run("install cube wii ps2");
    pc.publish("dolphin", "2.0", &[("dolphin.exe", "2")]);
    fs::write(pc.file("dolphin/user/emu.ini"), "mine").unwrap();
    let (is_done, lines) = pc.run("update --check");
    assert!(is_done);
    assert_eq!(lines, ["dolphin 1.0 -> 2.0", "ps2 is up to date"]);
    assert_eq!(pc.text("dolphin/dolphin.exe"), "1");
    assert!(pc.run("update").0);
    assert_eq!(
        (pc.text("dolphin/dolphin.exe"), pc.text("dolphin/user/emu.ini")),
        ("2".into(), "mine".into())
    );
}

// spec 07 R35
#[test]
fn two_installs_never_run_at_once() {
    let pc = pc();
    let _held = Store::open(&pc.server.app.paths.emulators()).unwrap();
    assert_eq!(pc.run("install ds"), (false, vec!["FAILED: another install is running".to_owned()]));
    assert!(pc.run("list").0);
}

/// A GameCore may be running on the PC of whoever runs the tests.
// spec 07 R28
#[test]
fn a_fake_pc_asks_nothing_of_a_running_gamecore() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let mut server = TestServer::on(Os::Windows);
    let config = Config::from(|name| (name == "GAMECORE_BACKEND_PORT").then(|| port.clone()), "v1");
    server.app = App::new(server.app.paths.roots().clone(), config, server.app.machine.clone());
    let pc = pc_with(server);
    assert!(pc.run("install ps2").0 && pc.run("reconfigure ps2").0);
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

// ── list, reconfigure, verify ──

#[test]
fn the_list_tells_a_tile_from_a_program() {
    let pc = pc();
    pc.run("install cube ps2 tv");
    fs::remove_file(pc.file("pcsx2/pcsx2.exe")).unwrap();
    let seen = |id| {
        let row = pc.row(id);
        (row.installed, row.present)
    };
    assert_eq!(seen("cube"), (true, Some(true)));
    assert_eq!(seen("wii"), (false, Some(true)));
    assert_eq!(seen("ps2"), (true, Some(false)));
    assert_eq!(seen("ds"), (false, Some(false)));
    assert_eq!(seen("ps4").1, Some(true));
    assert_eq!(seen("tv").1, None);
    let (_, lines) = pc.run("list");
    assert!(
        lines.contains(&"  installed  ps2           PS2  1.0  its program is missing".to_owned()),
        "{lines:?}"
    );
    let (_, lines) = pc.run("list --json");
    let rows: Vec<Value> = serde_json::from_str(&lines[0]).unwrap();
    let cube = rows.iter().find(|row| row["id"] == "cube").unwrap();
    assert_eq!(
        *cube,
        json!({"id": "cube", "kind": "emulator", "label": "CUBE", "platform": "cube", "origin": "shipped",
            "offered": true, "removed": false, "installed": true, "present": true, "version": "1.0"})
    );
}

#[test]
fn the_page_is_told_what_of_an_owners_pack_is_left_out() {
    let pc = pc();
    let folder = pc.server.app.paths.local_packs().join("own");
    fs::create_dir_all(&folder).unwrap();
    let pack = json!({"id": "own", "kind": "app", "label": "Own", "platform": "App", "color": "#000000",
        "windows": {}, "launch": {"path": "/bin/own"}, "postInstall": [{"run": ["x"]}]});
    fs::write(folder.join("pack.json"), pack.to_string()).unwrap();
    assert_eq!((pc.row("own").origin, pc.row("own").restricted), ("local", vec!["postInstall".to_owned()]));
    assert!(pc.row("ps2").restricted.is_empty());
}

/// What the wizard and the settings page show: every console and application on both systems, each with a way
/// to get its program there.
#[test]
fn the_packs_of_the_release_are_offered_and_can_be_installed() {
    for system in [Os::Linux, Os::Windows] {
        let app = &packs::testing::shipped(system).app;
        let rows = commands::list(app).unwrap();
        assert_eq!(rows.iter().filter(|row| row.is_offered).count(), 41, "44, less the 3 former shared ones");
        for row in rows {
            let pack = packs::pack(app, &row.id).unwrap();
            let is_brought = match &pack.install {
                Some(install) => install.is_for(system),
                // Native ports, pages of the shell, and programs with an installer of their own.
                None => {
                    let is_page = ["browser", "youtube", "twitch"].contains(&row.id.as_str());
                    pack.ports_only || is_page || pack.hooks
                }
            };
            assert!(is_brought && row.logo.is_some(), "{system:?} {}", row.id);
        }
    }
}

// spec 07 R45
#[test]
fn reconfigure_puts_gamecores_settings_back() {
    let pc = pc();
    pc.run("install ps2");
    fs::write(pc.file("pcsx2/user/emu.ini"), "broken").unwrap();
    assert!(pc.run("reconfigure ps2").0);
    assert_eq!(pc.text("pcsx2/user/emu.ini"), "ours");
    assert_eq!(pc.run("reconfigure ds"), (false, vec!["FAILED ds: it is not installed".to_owned()]));
}

// spec 07 R38
#[test]
fn verify_names_what_an_antivirus_took() {
    let pc = pc();
    pc.publish("melonds", "1.0", &[("melonds.exe", "1"), ("lib.dll", "1")]);
    pc.run("install ds ps2");
    assert!(pc.run("verify ds ps2").0);
    fs::remove_file(pc.file("melonds/lib.dll")).unwrap();
    let (is_done, lines) = pc.run("verify ds ps2");
    assert!(!is_done && lines.contains(&"ps2: OK".to_owned()));
    assert!(lines[0].starts_with("FAILED ds: ") && lines[0].ends_with("lib.dll is missing"), "{lines:?}");
}

// spec 07 R27
#[test]
fn verify_says_when_nobody_can_tell() {
    let pc = pc_with(TestServer::on(Os::Linux));
    let home = pc.server.app.paths.shipped_packs().join("psp");
    fs::create_dir_all(&home).unwrap();
    let pack = json!({"id": "psp", "kind": "emulator", "label": "PSP", "platform": "psp",
        "color": "#000000", "order": 9, "linux": {},
        "install": {"provider": "flatpak", "appIds": ["org.a"]},
        "launch": {"path": "flatpak", "args": "run org.a"}, "roms": {"dir": "emu/psp", "extensions": []},
        "perGame": {"supported": false, "why": "Nobody tried."}});
    fs::write(home.join("pack.json"), pack.to_string()).unwrap();
    pc.server.pc().refuse("packages", true);
    let said = (true, vec!["psp: ? the system could not say whether it is there".to_owned()]);
    assert_eq!(pc.run("verify psp"), said);
}

#[test]
fn what_is_typed_wrong_changes_nothing() {
    let pc = pc();
    for words in [
        "install nope",
        "install ds nope",
        "remove ../x",
        "update nope",
        "install",
        "install dolphin",
        "fly",
        "list -x",
    ] {
        assert!(!pc.refusal(words).is_empty(), "{words}");
    }
    assert!(pc.tiles().is_empty());
}

// ── the page ──

async fn end_of(events: &mut tokio::sync::broadcast::Receiver<Arc<str>>) -> Value {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(20), events.recv()).await.unwrap().unwrap();
        let mut frame: Value = serde_json::from_str(&frame).unwrap();
        if frame["event"] == "catalog:done" {
            return frame["data"].take();
        }
    }
}

// spec 07 R46
#[tokio::test]
async fn the_page_has_one_operation_at_a_time_and_its_reason() {
    let pc = pc();
    let mut events = pc.server.app.events.subscribe();
    // Its place is taken before the answer, and `ps2` waits for this lock.
    let held = Store::open(&pc.server.app.paths.emulators()).unwrap();
    let answer = pc.server.post("/api/catalog/ps2/install", Value::Null).await;
    assert_eq!(answer.json(), json!({"ok": true, "message": "install ps2 started"}));
    assert_eq!(pc.server.get("/api/catalog/busy").await.json(), json!({"busy": true}));
    let second = pc.server.post("/api/catalog/ds/install", Value::Null).await;
    assert_eq!(second.status, 409);
    assert_eq!(
        end_of(&mut events).await,
        json!({"action": "install", "id": "ps2",
        "success": false, "message": "another install is running"})
    );
    drop(held);

    assert_eq!(pc.server.get("/api/catalog/busy").await.json(), json!({"busy": false}));
    assert_eq!(pc.server.post("/api/catalog/ps2/install", Value::Null).await.status, 200);
    assert_eq!(
        end_of(&mut events).await,
        json!({"action": "install", "id": "ps2",
        "success": true, "message": ""})
    );
    assert_eq!(pc.server.post("/api/catalog/dolphin/install", Value::Null).await.status, 404);
    let rows = pc.server.get("/api/catalog").await.json();
    assert_eq!(rows[0]["id"], "tv", "applications come first, as in the Python editions");
}
