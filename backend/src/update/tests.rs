use std::{
    env, fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    process::Command,
    thread,
    time::Instant,
};

use axum::http::StatusCode;
use platform::Os;
use serde_json::json;
use tokio::sync::broadcast::Receiver;

use super::*;
use crate::{foundation::url::Url, server::testing::TestServer};

/// Set for the program the tests start: this very one, which then plays the updater.
const PLAYS: &str = "GAMECORE_TEST_UPDATER";

/// Not a test of its own.
#[test]
fn updater() {
    match env::var(PLAYS).as_deref() {
        Ok("works") => println!("[update] one\n[update] two"),
        Ok("fails") => {
            eprintln!("[update] ERROR: no room");
            std::process::exit(1);
        }
        Ok("hangs") => thread::sleep(Duration::from_secs(60)),
        _ => {}
    }
}

fn updater_that(plays: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["--exact", "update::tests::updater", "--nocapture"]).env(PLAYS, plays);
    command
}

/// The lines, and what `update:done` says.
async fn until_done(events: &mut Receiver<std::sync::Arc<str>>) -> (Vec<String>, Value) {
    let mut lines = Vec::new();
    loop {
        let frame: Value = serde_json::from_str(&events.recv().await.unwrap()).unwrap();
        match frame["event"].as_str().unwrap() {
            "update:log" => lines.push(frame["data"]["line"].as_str().unwrap().to_owned()),
            "update:done" => return (lines, frame["data"].clone()),
            _ => {}
        }
    }
}

// spec 11 R79
#[tokio::test]
async fn one_update_at_a_time_and_another_one_afterwards() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    for (plays, success, line) in
        [("works", true, "[update] two"), ("fails", false, "[update] ERROR: no room")]
    {
        run::start_command(&server.app, updater_that(plays), Duration::from_secs(60)).unwrap();
        assert_eq!(server.get("/api/update/status").await.json(), json!({"running": true}));
        let refused = run::start_command(&server.app, updater_that("works"), Duration::from_secs(60));
        assert_eq!(refused.unwrap_err().words(), "an update is already running");
        let (lines, done) = until_done(&mut events).await;
        assert!(lines.iter().any(|said| said == line), "{lines:?}");
        assert_eq!(done, json!({"success": success, "code": i32::from(!success)}));
        assert_eq!(server.get("/api/update/status").await.json(), json!({"running": false}));
    }
}

// spec 11 R79
#[tokio::test]
async fn a_missing_updater_is_said_and_leaves_no_lock() {
    let server = TestServer::start();
    for _ in 0..2 {
        let answer = server.post("/api/update/apply", json!({})).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert!(answer.json()["detail"].as_str().unwrap().starts_with("Update script not found: "));
    }
    let mut events = server.app.events.subscribe();
    run::start_command(&server.app, Command::new("/no/such/program"), Duration::from_secs(5)).unwrap();
    let (lines, done) = until_done(&mut events).await;
    assert!(lines[0].starts_with("[ERROR] "));
    assert_eq!(done, json!({"success": false, "code": -1}));
}

// spec 11 R80, spec 08 R85
#[tokio::test]
async fn an_updater_that_hangs_is_ended_at_the_limit() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    let start = Instant::now();
    run::start_command(&server.app, updater_that("hangs"), Duration::from_secs(1)).unwrap();
    let (lines, done) = until_done(&mut events).await;
    assert_eq!(lines.last().unwrap(), "[ERROR] Update timed out after 1s — aborted.");
    assert_eq!(done, json!({"success": false, "code": -1}));
    assert!(start.elapsed() < Duration::from_secs(20));
}

// spec 11 R98
#[tokio::test]
async fn a_version_put_back_is_told_and_another_story_is_not() {
    let server = TestServer::start();
    let folder = server.app.paths.roots().state.join("update");
    fs::create_dir_all(&folder).unwrap();
    // As the Windows edition in Python writes it, with more than is read.
    for (from, result, failed) in [
        ("v1.2.3", "rolled-back", Some("v2.0.0")),
        ("v1.2.3", "failed", Some("v2.0.0")),
        ("v1.2.3", "installed", None),
        ("v1.1.0", "failed", None),
    ] {
        let last = json!({"from": from, "to": "v2.0.0", "result": result, "detail": "d", "finished": "f"});
        fs::write(folder.join("last-update.json"), last.to_string()).unwrap();
        let status = server.get("/api/update/status").await.json();
        assert_eq!(status.get("failed").and_then(Value::as_str), failed, "{from} {result}");
    }
    let unnamed = json!({"from": "v1.2.3", "to": "", "result": "failed", "detail": "d", "finished": "f"});
    for text in [unnamed.to_string(), "{ torn".to_owned()] {
        fs::write(folder.join("last-update.json"), text).unwrap();
        assert_eq!(server.get("/api/update/status").await.json(), json!({"running": false}));
    }
}

/// Answers once with this body, as GitHub.
fn github(body: String) -> Url {
    github_with("200 OK", body)
}

fn github_with(status: &'static str, body: String) -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/latest", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let _ = client.read(&mut [0; 2048]);
        let _ = write!(
            client,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    Url::new(address)
}

// spec 11 R112
#[tokio::test]
async fn the_newest_release_is_compared_and_its_archive_named() {
    let asset = |name: &str| json!({"name": name, "browser_download_url": format!("https://x/{name}")});
    let both = json!([asset("gamecore-ota.tar.gz"), asset("gamecore-ota.zip")]);
    for (system, name) in [(Os::Linux, "gamecore-ota.tar.gz"), (Os::Windows, "gamecore-ota.zip")] {
        let server = TestServer::on(system);
        let ask = async |tag: &str, assets: &Value| {
            let url = github(json!({"tag_name": tag, "assets": assets}).to_string());
            serde_json::to_value(check::newest(&server.app, url).await.unwrap()).unwrap()
        };
        assert_eq!(
            ask("v1.10.0", &both).await,
            json!({"update_available": true, "current": "v1.2.3", "latest": "v1.10.0",
                "download_url": format!("https://x/{name}")})
        );
        assert_eq!(ask("v1.3.0", &json!([])).await["download_url"], "");
        for tag in ["v1.2.3", "v1.2.3-rc1", "v0.9.9", "nightly", ""] {
            assert_eq!(
                ask(tag, &both).await,
                json!({"update_available": false, "current": "v1.2.3", "latest": tag})
            );
        }
    }
}

#[tokio::test]
async fn an_answer_that_is_not_a_release_is_an_unreachable_github() {
    let server = TestServer::start();
    for url in [github("<html>".to_owned()), Url::new("http://127.0.0.1:1/latest")] {
        let error = check::newest(&server.app, url).await.unwrap_err().words();
        assert!(error.starts_with("GitHub unreachable: "), "{error}");
    }
    let none = check::newest(&server.app, github_with("404 Not Found", "{}".to_owned())).await;
    assert_eq!(none.unwrap_err().words(), "GitHub has no release of GameCore yet.");
}

fn theme(folder: &Path, name: &str, version: &str, content: &str) {
    fs::create_dir_all(folder.join(name).join("img")).unwrap();
    fs::write(folder.join(name).join("theme.json"), json!({"version": version}).to_string()).unwrap();
    fs::write(folder.join(name).join("img/a.svg"), content).unwrap();
}

// spec 11 R23
#[test]
fn a_newer_theme_replaces_the_shipped_one_and_never_the_player_s() {
    let folder = tempfile::tempdir().unwrap();
    let (shipped, installed) = (folder.path().join("shipped"), folder.path().join("themes"));
    for name in ["absent", "older", "same", "newer", "unreadable"] {
        theme(&shipped, name, "1.10.0", "new");
    }
    fs::create_dir_all(installed.join("absent")).unwrap();
    for (name, version) in [("older", "1.9.0"), ("same", "1.10.0"), ("newer", "2.0"), ("mine", "0.1")] {
        theme(&installed, name, version, "old");
    }
    theme(&installed, "unreadable", "", "old");
    theme(&installed, ".incoming-older", "1.0", "left by a cut");
    assert_eq!(deliver::themes(&shipped, &installed).unwrap(), ["absent", "older"]);
    let picture = |name: &str| fs::read_to_string(installed.join(name).join("img/a.svg")).unwrap();
    for (name, is) in [
        ("absent", "new"),
        ("older", "new"),
        ("same", "old"),
        ("newer", "old"),
        ("mine", "old"),
        ("unreadable", "old"),
    ] {
        assert_eq!(picture(name), is, "{name}");
    }
    assert_eq!(picture(".prev/older"), "old");
    assert!(!installed.join(".incoming-older").exists());
    assert!(deliver::themes(&shipped, &installed).unwrap().is_empty());
    assert!(deliver::themes(&folder.path().join("none"), &installed).unwrap().is_empty());
}

// spec 11 R100
#[test]
fn a_new_player_s_folder_gets_the_themes_and_the_program_folder_nothing() {
    let server = TestServer::start();
    let app = &server.app;
    let root = &app.paths.roots().root;
    theme(&root.join("themes"), "jelly", "1.0", "new");
    let before = fs::read_dir(root).unwrap().count();
    deliver(app).unwrap();
    assert!(app.paths.themes().join("jelly/theme.json").is_file());
    assert_eq!(app.update.delivered.read().version, "v1.2.3");
    assert_eq!(fs::read_dir(root).unwrap().count(), before);
}

// spec 11 R94
#[test]
fn a_new_version_brings_its_tiles_once_and_a_removed_one_stays_off() {
    let server = TestServer::start();
    let app = &server.app;
    let pack = app.paths.roots().root.join("catalog/tube");
    fs::create_dir_all(&pack).unwrap();
    let text = json!({"id": "tube", "kind": "app", "label": "Tube", "platform": "App", "color": "#ff0000",
        "launch": {"path": "/bin/tube"}});
    fs::write(pack.join("pack.json"), text.to_string()).unwrap();
    let tiles = || crate::packs::tiles(app).unwrap().len();
    deliver(app).unwrap();
    assert_eq!(tiles(), 1);
    crate::packs::remove_tiles(app, &[crate::foundation::ids::PackId::parse("tube").unwrap()]).unwrap();
    app.update
        .delivered
        .change(|delivered| {
            delivered.version.clear();
            Ok(())
        })
        .unwrap();
    deliver(app).unwrap();
    assert_eq!(tiles(), 0);
}

/// DuckStation of the Linux edition in Python: `bin/` left with the version before.
#[test]
fn an_appimage_of_the_python_edition_is_brought_with_its_tile() {
    let server = crate::packs::testing::shipped(Os::Linux);
    let app = &server.app;
    let former = app.paths.roots().root.join(".update/previous/bin");
    fs::create_dir_all(&former).unwrap();
    fs::write(former.join("duckstation.AppImage"), b"\x7fELF of the player").unwrap();
    let row = json!([{"id": "duckstation", "type": "emulator", "label": "PlayStation", "platform": "PS1",
        "color": "#000000", "path": "bin/duckstation.AppImage", "args": "-nogui -fullscreen"}]);
    fs::write(app.paths.config_file("systems.json"), row.to_string()).unwrap();
    // No program of that name in `bin/` any more, nor one of the owner in `lib/`.
    server.pc().refuse("programs", true);
    deliver(app).unwrap();
    server.pc().refuse("programs", false);
    let tiles = crate::packs::tiles(app).unwrap();
    let tile = tiles.iter().find(|tile| tile.id.as_str() == "duckstation").unwrap();
    let place = app.paths.emulators().join("duckstation/duckstation.AppImage");
    assert_eq!(Path::new(&tile.path), place);
    assert_eq!(fs::read(&place).unwrap(), b"\x7fELF of the player");
    assert!(crate::packs::launch_plan(app, tile, None).is_ok());
}

// spec 11 R24
#[test]
fn a_fresh_install_gets_the_bezels_of_its_packs_and_one_deleted_does_not_come_back() {
    let server = TestServer::start();
    let app = &server.app;
    for (id, bezel) in [("tube", "shipped"), ("famicom", "shipped")] {
        let pack = app.paths.roots().root.join("catalog").join(id);
        fs::create_dir_all(&pack).unwrap();
        let text = json!({"id": id, "kind": "app", "label": id, "platform": "App", "color": "#ff0000",
            "launch": {"path": "/bin/tube"}, "overlay": {"asset": format!("{id}.png")}});
        fs::write(pack.join("pack.json"), text.to_string()).unwrap();
        fs::write(pack.join("bezel.png"), bezel).unwrap();
    }
    let bezel = |id: &str| app.paths.overlays().join(format!("{id}.png"));
    fs::create_dir_all(app.paths.overlays()).unwrap();
    fs::write(bezel("famicom"), "mine").unwrap();
    deliver(app).unwrap();
    assert_eq!(fs::read_to_string(bezel("tube")).unwrap(), "shipped");
    assert_eq!(fs::read_to_string(bezel("famicom")).unwrap(), "mine");
    fs::remove_file(bezel("tube")).unwrap();
    let is_older = |delivered: &mut Delivered| {
        delivered.version.clear();
        Ok(())
    };
    app.update.delivered.change(is_older).unwrap();
    deliver(app).unwrap();
    assert!(!bezel("tube").exists());
}
