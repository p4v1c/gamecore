//! The routes, on a temporary folder and a fake PC.

use std::time::Duration;

use axum::http::StatusCode;
use platform::Os;
use serde_json::{Value, json};

use super::{bring_back, clamp_percent, kept::settle};
use crate::server::testing::TestServer;

#[tokio::test]
async fn the_page_reads_the_volume_and_the_outputs() {
    let server = TestServer::start();
    assert_eq!(server.get("/api/settings/audio").await.json(), json!({"volume": 40, "muted": false}));
    let outputs = json!([{"id": "49", "name": "Living Room TV (HDMI)", "default": true},
        {"id": "52", "name": "Invented Headset", "default": false}]);
    assert_eq!(server.get("/api/settings/audio/sinks").await.json(), outputs);
}

#[tokio::test]
async fn a_volume_is_set_and_told_to_every_screen() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    let answer = server.post("/api/settings/audio/volume", json!({"volume": 130})).await;
    assert_eq!(answer.json(), json!({"ok": true, "volume": 100}));
    assert_eq!(server.pc().calls(), ["audio: volume 100"]);
    assert_eq!(
        &*events.try_recv().unwrap(),
        r#"{"event":"audio:changed","data":{"volume":100,"muted":false}}"#
    );
}

#[tokio::test]
async fn another_output_is_chosen() {
    let server = TestServer::start();
    assert_eq!(
        server.post("/api/settings/audio/sink", json!({"sink": "52"})).await.json(),
        json!({"ok": true})
    );
    assert_eq!(server.get("/api/settings/audio/sinks").await.json()[1]["default"], true);
}

#[tokio::test]
async fn a_pc_that_does_not_answer_still_gives_a_page() {
    let server = TestServer::start();
    server.pc().refuse("audio", true);
    assert_eq!(server.get("/api/settings/audio").await.json(), json!({"volume": 100, "muted": false}));
    assert_eq!(server.get("/api/settings/audio/sinks").await.json(), json!([]));
    let refused = server.post("/api/settings/audio/volume", json!({"volume": 10})).await;
    assert_eq!((refused.status, refused.json()["ok"].clone()), (StatusCode::OK, json!(false)));
}

#[tokio::test]
async fn a_body_of_another_shape_is_a_422_with_a_sentence() {
    let server = TestServer::start();
    let refused = server.post("/api/settings/audio/volume", json!({"volume": "loud"})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.json()["detail"].is_string());
}

#[test]
fn a_volume_stays_between_0_and_100() {
    assert_eq!([-5, 0, 45, 1000].map(clamp_percent), [0, 0, 45, 100]);
}

/// `name` plays. `whose`: `sound_id`, or on Windows `process`.
fn plays(server: &TestServer, name: &str, whose: Value) {
    let mut body = json!({"name": name});
    body.as_object_mut().unwrap().extend(whose.as_object().unwrap().clone());
    server.pc().happen("plays", &body).unwrap();
}

async fn programs(server: &TestServer) -> Vec<Value> {
    server.get("/api/settings/audio/apps").await.json().as_array().unwrap().clone()
}

/// With a game of a console, started.
async fn over_a_game(system: Os) -> TestServer {
    let server = TestServer::on(system);
    let config = server.app.paths.config();
    let grid = json!([{"id": "snes", "type": "emulator", "label": "SNES", "path": "/bin/emu", "args": "",
        "romsPath": "emu/snes/"}]);
    let apps = json!([{"id": "web", "kind": "app", "label": "Browser", "path": "/bin/web"}]);
    std::fs::write(config.join("systems.json"), grid.to_string()).unwrap();
    std::fs::write(config.join("apps.json"), apps.to_string()).unwrap();
    let rom = server.app.paths.roots().data.join("emu/snes/Meadow Quest (USA).sfc");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, "rom").unwrap();
    let started = server.post("/api/games/launch", json!({"system_id": "snes", "rom_path": rom})).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.json());
    server
}

#[tokio::test]
async fn one_row_per_program_under_the_name_a_person_knows() {
    let server = over_a_game(Os::Linux).await;
    plays(&server, "Some player <b>", json!({}));
    plays(&server, "speech-dispatcher-dummy", json!({"is_silent": true}));
    for (name, id) in [("b", "web"), ("c", "discord"), ("d", "interface"), ("s1", "snes"), ("s2", "snes")] {
        plays(&server, name, json!({"sound_id": id, "is_silent": id == "discord"}));
    }
    let row = |id: &str, name: &str, kind: &str| json!({"id": id, "name": name, "kind": kind, "volume": 100, "muted": false, "paused": false});
    let wanted = [
        row("snes", "Meadow Quest", "game"),
        row("web", "Browser", "app"),
        row("discord", "Discord", "app"),
        row("other:Some player <b>", "Some player <b>", "other"),
    ];
    assert_eq!(programs(&server).await, wanted);
    server.post("/api/games/background", json!(null)).await;
    assert_eq!(programs(&server).await[0]["paused"], true);
}

#[tokio::test]
async fn windows_knows_a_game_by_its_process() {
    let server = over_a_game(Os::Windows).await;
    // The first program of the fake PC.
    plays(&server, "retroarch", json!({"process": 1001}));
    // The browser and Discord are the program of the interface: whose process it is comes first.
    plays(&server, "GameCore", json!({"process": 1002, "sound_id": "interface"}));
    let ids: Vec<_> = programs(&server).await.iter().map(|row| row["id"].clone()).collect();
    assert_eq!(ids, ["snes"]);
}

#[tokio::test]
async fn a_level_goes_to_every_stream_of_that_program_and_to_no_other() {
    let server = TestServer::start();
    for (name, id) in [("s1", "snes"), ("c", "discord"), ("s2", "snes")] {
        plays(&server, name, json!({"sound_id": id}));
    }
    let set = async |body: Value| server.post("/api/settings/audio/app", body).await;
    assert_eq!(set(json!({"app": "snes", "volume": 35})).await.json(), json!({"ok": true}));
    set(json!({"app": "discord", "muted": true})).await;
    // Zero is no wish to hear it again, and the mute alone leaves the level.
    set(json!({"app": "discord", "volume": -5})).await;
    set(json!({"app": "discord", "volume": 400})).await;
    let wanted = [
        "audio: s1: Some(35) Some(false)",
        "audio: s2: Some(35) Some(false)",
        "audio: c: None Some(true)",
        "audio: c: Some(0) None",
        "audio: c: Some(100) Some(false)",
    ];
    assert_eq!(server.pc().calls(), wanted);
}

// A frozen game takes half a second to obey.
#[tokio::test]
async fn presses_that_wait_become_one_change() {
    let server = TestServer::start();
    plays(&server, "s1", json!({"sound_id": "snes"}));
    plays(&server, "c", json!({"sound_id": "discord"}));
    let busy = server.app.settings.audio.changes.lock().await;
    let set = |body: Value| server.post("/api/settings/audio/app", body);
    let (first, second, third, other, ()) = tokio::join!(
        set(json!({"app": "snes", "volume": 40})),
        set(json!({"app": "snes", "volume": 35})),
        set(json!({"app": "snes", "muted": true})),
        set(json!({"app": "discord", "volume": 10})),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(busy);
        }
    );
    for answer in [first, second, third, other] {
        assert_eq!(answer.json(), json!({"ok": true}));
    }
    assert_eq!(server.pc().calls(), ["audio: s1: Some(35) Some(true)", "audio: c: Some(10) Some(false)"]);
}

#[tokio::test]
async fn what_is_not_listed_cannot_be_changed() {
    let server = TestServer::start();
    plays(&server, "GameCore", json!({"sound_id": "interface"}));
    for id in ["--help", "interface", "gone", "", "GameCore"] {
        let refused = server.post("/api/settings/audio/app", json!({"app": id, "volume": 10})).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{id}");
    }
    assert!(server.pc().calls().is_empty());
}

#[tokio::test]
async fn a_pc_that_does_not_say_who_plays_is_not_a_silent_one() {
    let server = TestServer::start();
    assert!(programs(&server).await.is_empty());
    server.pc().refuse("audio", true);
    let answer = server.get("/api/settings/audio/apps").await;
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer.json(), json!({"detail": "Could not read which applications are playing"}));
}

// Windows gives a program the level its file had last, and one file is the interface, the browser and Discord.
#[tokio::test]
async fn a_level_comes_back_to_the_program_it_was_given_to_and_to_no_other() {
    let server = over_a_game(Os::Windows).await;
    let shell = |name: &str| plays(&server, name, json!({"process": 1002, "sound_id": "interface"}));
    let calls =
        || server.pc().calls().into_iter().filter(|call| call.starts_with("audio")).collect::<Vec<_>>();
    plays(&server, "first", json!({"process": 1001}));
    shell("interface");
    settle(&server.app).unwrap();
    assert!(calls().is_empty(), "nothing was ever asked: what Windows remembers stays");
    // Set in the volume mixer of Windows, before the first level was ever kept.
    let quiet = json!({"name": "quiet", "process": 1002, "sound_id": "interface", "percent": 80});
    server.pc().happen("plays", &quiet).unwrap();
    server.post("/api/settings/audio/app", json!({"app": "snes", "volume": 30})).await;
    server.post("/api/settings/audio/app", json!({"app": "snes", "muted": true})).await;
    settle(&server.app).unwrap();
    assert!(!calls().iter().any(|call| call.contains("quiet")), "what played already stays as it is");
    let file = std::fs::read_to_string(server.app.paths.config_file("app-volumes.json")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), json!({"snes": {"volume": 30, "muted": true}}));

    let before = calls().len();
    plays(&server, "second", json!({"process": 1001}));
    plays(&server, "Firefox", json!({"process": 7}));
    for _ in 0..2 {
        settle(&server.app).unwrap();
    }
    assert_eq!(
        calls().split_off(before),
        ["audio: second: Some(30) Some(true)"],
        "once, and Firefox is not ours"
    );
    // The next interface starts with the level of Discord, muted.
    let body =
        json!({"name": "again", "process": 1002, "sound_id": "interface", "percent": 5, "muted": true});
    server.pc().happen("plays", &body).unwrap();
    settle(&server.app).unwrap();
    assert_eq!(calls().last().unwrap(), "audio: again: Some(100) Some(false)");
}

// Discord, muted, was heard for 0.86 s at its start: the look was once a second.
#[tokio::test]
async fn a_program_that_starts_has_its_level_before_it_is_well_heard() {
    let server = over_a_game(Os::Windows).await;
    plays(&server, "first", json!({"process": 1001}));
    server.post("/api/settings/audio/app", json!({"app": "snes", "muted": true})).await;
    let looks = tokio::spawn(bring_back(server.app.clone()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    plays(&server, "second", json!({"process": 1001}));
    tokio::time::sleep(Duration::from_millis(600)).await;
    looks.abort();
    assert!(server.app.machine.audio.streams().unwrap().iter().all(|stream| stream.level.muted));
}

#[tokio::test]
async fn a_program_that_is_ending_does_not_keep_the_others_from_their_level() {
    let server = over_a_game(Os::Windows).await;
    plays(&server, "ending", json!({"process": 1001}));
    plays(&server, "alive", json!({"process": 1001}));
    server.pc().refuse("ending", true);
    let heard =
        || server.app.machine.audio.streams().unwrap().iter().map(|it| it.level.percent).collect::<Vec<_>>();
    server.post("/api/settings/audio/app", json!({"app": "snes", "volume": 30})).await;
    assert_eq!(heard(), [100, 30]);

    plays(&server, "next", json!({"process": 1001}));
    settle(&server.app).unwrap();
    assert_eq!(heard(), [100, 30, 30]);
    server.pc().refuse("ending", false);
    settle(&server.app).unwrap();
    assert_eq!(heard()[1..], [30, 30]);
}

#[tokio::test]
async fn linux_keeps_the_levels_by_itself() {
    let server = TestServer::start();
    plays(&server, "s1", json!({"sound_id": "snes"}));
    server.post("/api/settings/audio/app", json!({"app": "snes", "volume": 30})).await;
    assert!(!server.app.paths.config_file("app-volumes.json").exists());
}
