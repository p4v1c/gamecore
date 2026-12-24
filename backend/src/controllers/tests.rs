//! The pads of a fake PC, from their arrival to what the page and the bus say.

use futures_util::StreamExt;
use platform::Os;
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error as SocketError, Message},
};

use super::*;
use crate::server::testing::TestServer;

type Frames = Receiver<std::sync::Arc<str>>;

/// Starts the tasks, and waits for the first look at the pads.
async fn running(system: Os) -> (TestServer, Frames) {
    let server = TestServer::on(system);
    let events = server.app.events.subscribe();
    start_tasks(&server).await;
    (server, events)
}

async fn start_tasks(server: &TestServer) {
    tokio::spawn(watch::watch(server.app.clone()));
    tokio::spawn(reconcile::watch(server.app.clone()));
    until(|| server.app.controllers.roster().watch == roster::Watch::On).await;
}

async fn until(is_so: impl Fn() -> bool) {
    let looks = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), looks).await.expect("it never came");
}

/// The next event of this name. The others are passed over.
async fn next(events: &mut Frames, name: &str) -> Value {
    let wait = async {
        loop {
            let frame: Value = serde_json::from_str(&events.recv().await.unwrap()).unwrap();
            if frame["event"] == name {
                return frame["data"].clone();
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), wait).await.expect("it was never sent")
}

fn press(server: &TestServer, button: &str, is_down: bool) {
    let body = json!({"pad": 1, "button": button, "down": is_down});
    server.pc().happen("pad-button", &body).unwrap();
}

async fn players(server: &TestServer) -> Vec<Value> {
    let answer = server.get("/api/controllers/pads").await.json();
    answer["pads"].as_array().unwrap().iter().map(|pad| json!([pad["player"], pad["id"]])).collect()
}

// spec 06 R23
#[tokio::test]
async fn a_pad_that_comes_and_goes_is_said() {
    let (server, mut events) = running(Os::Linux).await;
    let first = [json!([1, "02:00:00:00:00:01"]), json!([2, "f00d:0001"])];
    assert_eq!(players(&server).await, first);

    server.pc().happen("pad-plugged", &json!({"pad": 3})).unwrap();
    // The first one said: those that were there at the start came without a word.
    let connected = next(&mut events, "gp:connected").await;
    assert_eq!(
        connected,
        json!({"player": 3, "label": "DualSense Wireless Controller", "vendor": "054c",
        "product": "0ce6", "unmapped": false, "unconfigured": [], "autoconfigOff": []})
    );

    server.pc().happen("pad-gone", &json!({"pad": 1})).unwrap();
    let gone = next(&mut events, "gp:disconnected").await;
    assert_eq!(gone, json!({"player": 1, "label": "DualSense Wireless Controller"}));
    until(|| server.app.controllers.roster().occupied() == [1, 2]).await;
    assert_eq!(players(&server).await, [json!([1, "f00d:0001"]), json!([2, "02:00:00:00:00:03"])]);

    server.pc().happen("pad-gone", &json!({"pad": 2})).unwrap();
    next(&mut events, "gp:disconnected").await;
    server.pc().happen("pad-plugged", &json!({"pad": 2})).unwrap();
    assert_eq!(next(&mut events, "gp:connected").await["unmapped"], true, "SDL3 has no name for it");
}

// spec 06 R23
#[tokio::test]
async fn an_sdl_that_fails_does_not_lose_the_arrival() {
    let (server, mut events) = running(Os::Linux).await;
    server.pc().refuse("sdl", true);
    server.pc().happen("pad-plugged", &json!({"pad": 3})).unwrap();
    assert_eq!(next(&mut events, "gp:connected").await["player"], 3);
}

// spec 06 R22
#[tokio::test]
async fn a_pc_that_cannot_read_pads_makes_no_launch_wait() {
    let server = TestServer::start();
    server.pc().refuse("pads", true);
    watch::watch(server.app.clone()).await;
    let start = tokio::time::Instant::now();
    assert_eq!(await_profiled(&server.app, Duration::from_secs(8)).await, [""; 0]);
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(server.get("/api/controllers/pads").await.json(), json!({"pads": []}));
}

// spec 06 R24
#[tokio::test]
async fn a_launch_is_told_which_pads_are_not_ready() {
    const LIMIT: Duration = Duration::from_millis(150);
    let server = TestServer::start();
    server.app.controllers.roster().watch = roster::Watch::Starting;
    let start = tokio::time::Instant::now();
    let late = await_profiled(&server.app, LIMIT).await;
    assert_eq!(late, ["the first controller scan"]);
    assert!(start.elapsed() >= LIMIT);
}

#[tokio::test]
async fn the_page_describes_each_pad() {
    let (server, _events) = running(Os::Linux).await;
    let pads = server.get("/api/controllers/pads").await.json();
    assert_eq!(
        pads["pads"][0],
        json!({"id": "02:00:00:00:00:01", "player": 1,
        "name": "DualSense Wireless Controller", "kernelName": "DualSense Wireless Controller",
        "vendor": "054c", "product": "0ce6", "connection": "Bluetooth", "battery": 70, "charging": false,
        "known": "table", "controls": null, "analogTriggers": true})
    );
    assert_eq!(
        (&pads["pads"][1]["known"], &pads["pads"][1]["connection"]),
        (&json!("unknown"), &json!("USB"))
    );

    // `mapped` for the pad the mapping is really used for, and only for it.
    let mappings = &server.app.controllers.mappings;
    let line = |guid: &str| format!("{guid},Mine,a:b0,lefttrigger:b6,platform:Linux,");
    mappings
        .save(&[line("030000000df000000100000000000000"), line("050000004c050000e60c000000816800")])
        .unwrap();
    let pads = server.get("/api/controllers/pads").await.json();
    let layout = |pad: usize| {
        let pad = &pads["pads"][pad];
        json!([pad["known"], pad["controls"], pad["analogTriggers"]])
    };
    assert_eq!(layout(1), json!(["mapped", ["l2", "south"], false]));
    assert_eq!(layout(0), json!(["table", null, true]), "kept, but SDL is not told");
}

// spec 06 R41
#[tokio::test]
async fn a_battery_finds_its_player_by_the_address_of_the_pad() {
    for (system, level) in [(Os::Linux, 70), (Os::Windows, 60)] {
        let (server, _events) = running(system).await;
        let batteries = batteries(&server.app);
        assert_eq!(batteries.len(), 1, "the USB pad says nothing of a battery");
        assert_eq!((batteries[0].player, batteries[0].level, batteries[0].charging), (Some(1), level, false));
    }
}

// spec 06 R40
#[tokio::test]
async fn the_battery_of_a_wheel_is_not_shown() {
    let server = TestServer::start();
    server.pc().happen("pad-plugged", &json!({"pad": 1, "is_pad": false})).unwrap();
    start_tasks(&server).await;
    assert_eq!(batteries(&server.app), []);
}

// spec 06 R26, R33, R34
#[tokio::test]
async fn the_guide_button_twice_goes_home_and_the_chord_only_leaves_a_game() {
    let (server, mut events) = running(Os::Linux).await;
    press(&server, "start", true);
    press(&server, "select", true);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    press(&server, "start", false);
    for is_down in [true, false] {
        press(&server, "guide", is_down);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    press(&server, "guide", true);
    // Nothing came from the chord: this is the first one.
    assert_eq!(next(&mut events, "gp:guide").await, json!({"action": "home", "gesture": "guide"}));
}

/// No interface hears the pads there, and a console has nothing else.
#[tokio::test]
async fn the_guide_button_twice_comes_back_from_the_desktop_of_windows() {
    let (server, _events) = running(Os::Windows).await;
    server.post("/api/standby/desktop", json!({"active": true})).await;
    for is_down in [true, false] {
        press(&server, "guide", is_down);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    press(&server, "guide", true);
    let calls = || server.app.machine.fake.as_ref().unwrap().calls();
    until(|| calls().iter().any(|call| call.contains("leave the desktop"))).await;
}

#[tokio::test]
async fn the_switch_refuses_an_emulator_it_does_not_know() {
    let server = TestServer::start();
    let answer = server.post("/api/controllers/autoconfig", json!({"enabled": false, "pack": "../x"})).await;
    assert_eq!(answer.json(), json!({"ok": false, "error": "no such emulator: ../x"}));
    let answer = server.post("/api/controllers/autoconfig", json!({"pack": "nes"})).await;
    assert_eq!(answer.status, 422);
    assert!(!server.app.controllers.autoconfig.path().exists());
}

#[tokio::test]
async fn a_mapping_is_saved_listed_and_forgotten() {
    let server = capture::tests::with_one_pad(Os::Windows);
    let started = server.post("/api/controllers/mapping/start", Value::Null).await.json();
    let known =
        json!([started["ok"], started["controller"], started["vendor"], started["guids"], started["nodes"]]);
    let guid = "030000000df000000100000000000000";
    assert_eq!(known, json!([true, "Invented USB Pad", "f00d", [guid], ["sdl0"]]));
    assert_eq!(
        started["steps"][10],
        json!({"field": "lefttrigger", "kind": "axis", "label": "Left trigger (L2 / LT)"})
    );
    let optional = "guide leftstick lefttrigger righttrigger rightstick rightx righty";
    let listed: Vec<&str> =
        started["optional"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let mut wanted: Vec<&str> = optional.split(' ').collect();
    wanted.sort_unstable();
    assert_eq!(listed, wanted);

    let body = json!({"bindings": {"a": "b0"}});
    let saved = server.post("/api/controllers/mapping/commit", body.clone()).await.json();
    assert_eq!((&saved["ok"], &saved["served"]), (&json!(true), &json!(1)));
    let again = server.post("/api/controllers/mapping/commit", body).await.json();
    assert_eq!(again, json!({"ok": false, "error": "The mapping has ended. Start it again."}));
    assert!(server.pc().calls().contains(&"pads: load gamecontrollerdb.txt".to_owned()), "used at once");

    let listed = server.get("/api/controllers/mapping/saved").await.json();
    assert_eq!((&listed["saved"][0]["guid"], &listed["saved"][0]["served"]), (&json!(guid), &json!(true)));
    let forget = async || server.post("/api/controllers/mapping/forget", json!({"guid": guid})).await.json();
    assert_eq!(forget().await["forgotten"], true);
    assert_eq!(forget().await["forgotten"], false);
}

/// Reads the wizard's socket until it closes. Gives the events, and the code of the end.
async fn hear_all(
    socket: &mut (impl futures_util::Stream<Item = Result<Message, SocketError>> + Unpin),
) -> (Vec<Value>, u16) {
    let mut said = Vec::new();
    while let Some(message) = socket.next().await {
        match message.unwrap() {
            Message::Text(text) => said.push(serde_json::from_str(&text).unwrap()),
            Message::Close(frame) => return (said, frame.map_or(0, |frame| frame.code.into())),
            _ => {}
        }
    }
    (said, 0)
}

#[tokio::test]
async fn the_socket_tells_the_presses_and_ends_when_the_wizard_is_left() {
    let server = capture::tests::with_one_pad(Os::Linux);
    tokio::spawn(watch::watch(server.app.clone()));
    server.app.controllers.reader_started.cancelled().await;
    let listener = crate::server::listen(0).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(crate::server::serve(listener, server.app.clone()));
    let url = format!("ws://{address}/api/ws/controllers/mapping");

    let (mut socket, _) = connect_async(&url).await.unwrap();
    let (said, code) = hear_all(&mut socket).await;
    assert_eq!((said, code), (vec![json!({"event": "error", "data": {"error": capture::ENDED}})], 1000));

    server.post("/api/controllers/mapping/start", Value::Null).await;
    let (mut socket, _) = connect_async(&url).await.unwrap();
    let ready: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!((&ready["event"], &ready["data"]["nodes"]), (&json!("ready"), &json!(["/dev/input/event90"])));
    server.pc().happen("pad-input", &json!({"pad": 1, "kind": "button", "index": 4, "value": 1})).unwrap();
    let press: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(
        press,
        json!({"event": "input", "data": {"binding": "b4", "pressed": true, "kind": "button",
        "signed": "b4", "code": 4, "value": 1, "node": "/dev/input/event90"}})
    );
    // The page of a cancelled mapping must not go on reading the pad.
    assert_eq!(server.post("/api/controllers/mapping/cancel", Value::Null).await.json()["closed"], true);
    let (said, code) = hear_all(&mut socket).await;
    assert_eq!(
        (said, code),
        (vec![json!({"event": "ended", "data": {"reason": "the mapping has ended"}})], 1000)
    );
}

/// The page used to stay as it was for ten minutes, with nothing a pad could do about it.
#[tokio::test]
async fn the_socket_ends_when_the_pad_left_before_it_opened() {
    let server = capture::tests::with_one_pad(Os::Linux);
    let listener = crate::server::listen(0).await.unwrap();
    let url = format!("ws://{}/api/ws/controllers/mapping", listener.local_addr().unwrap());
    tokio::spawn(crate::server::serve(listener, server.app.clone()));
    server.post("/api/controllers/mapping/start", Value::Null).await;
    server.pc().happen("pad-gone", &json!({"pad": 1})).unwrap();

    let (mut socket, _) = connect_async(&url).await.unwrap();
    let heard = tokio::time::timeout(Duration::from_secs(5), hear_all(&mut socket)).await;
    let (said, _) = heard.expect("it must end");
    assert_eq!(said[1], json!({"event": "ended", "data": {"reason": "no input left"}}));
}

/// The pads may be out of some emulators already, with the switch still on.
#[tokio::test]
async fn a_switch_that_cannot_be_turned_off_sets_the_pads_up_again() {
    let server = TestServer::start();
    std::fs::create_dir_all(server.app.controllers.autoconfig.path()).unwrap();
    let answer = server.post("/api/controllers/autoconfig", json!({"enabled": false})).await;
    assert!(answer.status.is_server_error(), "{}", answer.status);
    let asked = tokio::time::timeout(Duration::from_secs(1), server.app.controllers.is_changed.notified());
    assert!(asked.await.is_ok(), "nothing asked for a new setup");
}
