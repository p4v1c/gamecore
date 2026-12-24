//! The launch on a fake PC, as the interface and the other features use it.

mod ending;
mod found_again;
mod pads;
mod real_processes;
mod refusals;
mod switching;

use std::{path::PathBuf, sync::Arc, time::Duration};

use platform::{EnvChange, Os};
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

use super::{Why, adopt, end, end_all, session, start, suspend};
use crate::{
    App,
    foundation::{GameKey, RunId, SystemId},
    packs::{LaunchPlan, Pack, PlanKind},
    server::testing::TestServer,
};

/// The grid of every test: a console with two games, another one, and an application.
fn console() -> TestServer {
    console_on(Os::Linux)
}

fn console_on(system: Os) -> TestServer {
    let server = TestServer::on(system);
    let tile = |id: &str, roms: Value| {
        json!({"id": id, "type": "emulator", "label": id.to_uppercase(), "path": "/bin/emu", "args": "--full",
            "romsPath": roms})
    };
    let grid =
        json!([tile("nes", json!("emu/nes/")), tile("snes", json!("emu/snes/")), tile("bare", Value::Null)]);
    let apps = json!([
        {"id": "tv", "kind": "app", "type": "application", "label": "TV", "path": "/bin/tv"},
        {"id": "gone", "kind": "app", "type": "application", "label": "Gone", "path": "/nowhere/app"},
        {"id": "web", "kind": "app", "label": "Browser", "path": "/bin/shell", "args": "--gamecore-browser"},
    ]);
    let config = server.app.paths.config();
    std::fs::write(config.join("systems.json"), grid.to_string()).unwrap();
    std::fs::write(config.join("apps.json"), apps.to_string()).unwrap();
    for rom in ["nes/one.nes", "nes/two.nes", "snes/one.nes"] {
        let path = server.app.paths.roots().data.join("emu").join(rom);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "rom").unwrap();
    }
    server
}

fn rom(server: &TestServer, name: &str) -> PathBuf {
    server.app.paths.roots().data.join("emu").join(name)
}

fn game(server: &TestServer, name: &str) -> Value {
    let system = name.split('/').next().unwrap();
    json!({"system_id": system, "rom_path": rom(server, name)})
}

fn app(id: &str) -> Value {
    json!({"system_id": id})
}

async fn launch(server: &TestServer, what: Value) -> (u16, Value) {
    ask(server, "launch", what).await
}

async fn ask(server: &TestServer, route: &str, body: Value) -> (u16, Value) {
    let answer = server.post(&format!("/api/games/{route}"), body).await;
    (answer.status.as_u16(), answer.json())
}

async fn running(server: &TestServer) -> Value {
    server.get("/api/games/session").await.json()
}

/// A pack with what a test wants of `launch`.
fn pack(id: &str, launch: Value) -> Arc<Pack> {
    let pack = json!({
        "id": id, "kind": "emulator", "label": id, "platform": id, "color": "#112233",
        "install": {"provider": "flatpak", "appIds": ["org.example.Emu"]}, "launch": launch,
    });
    Arc::new(serde_json::from_value(pack).unwrap())
}

pub(super) fn plan(id: &str, key: &str, kind: PlanKind, pack: Option<Arc<Pack>>) -> LaunchPlan {
    LaunchPlan {
        game: GameKey { game_key: key.into(), system_id: SystemId::parse(id).unwrap() },
        kind,
        label: id.to_uppercase(),
        pack,
        rom: None,
        program: "/bin/emu".into(),
        args: Vec::new(),
        env: EnvChange::default(),
        folder: None,
        as_user: false,
        fullscreen: None,
        port: None,
    }
}

/// The names of the events until one of them is `last`, and the data of that one.
async fn events_until(client: &mut Receiver<Arc<str>>, last: &str) -> (Vec<String>, Value) {
    let mut names = Vec::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(20), client.recv()).await;
        let frame = frame.unwrap_or_else(|_| panic!("no {last} after {names:?}")).unwrap();
        let frame: Value = serde_json::from_str(&frame).unwrap();
        names.push(frame["event"].as_str().unwrap().to_owned());
        if frame["event"] == last {
            return (names, frame["data"].clone());
        }
    }
}

/// What was asked of the processes and of the windows, in order.
fn asked(server: &TestServer) -> Vec<String> {
    let calls = server.pc().calls().into_iter();
    calls.filter(|call| call.starts_with("tree") || call.starts_with("game_windows: ra")).collect()
}

fn file(server: &TestServer) -> Option<Value> {
    let path = server.app.paths.config_file("session.json");
    Some(serde_json::from_slice(&std::fs::read(path).ok()?).unwrap())
}

/// As if this server had been cut: another `App` on the same folder and the same PC.
fn started_again(server: &TestServer) -> App {
    let config = crate::foundation::config::Config::from(|_| None, "v1.2.3");
    App::new(server.app.paths.roots().clone(), config, server.app.machine.clone())
}

async fn eventually(what: &str, mut is_so: impl AsyncFnMut() -> bool) {
    for _ in 0..500 {
        if is_so().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}");
}
