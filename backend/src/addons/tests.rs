//! The routes. Those that start the command are tested in `operation.rs`.

use std::{fs, time::Duration};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::is_installed;
use crate::server::testing::TestServer;

fn write_list(server: &TestServer, text: &str) {
    fs::write(server.app.paths.config_file("addons.json"), text).unwrap();
}

// spec 01 R63
#[tokio::test]
async fn an_absent_or_broken_list_is_an_empty_one() {
    for text in [None, Some("{ torn"), Some("[]"), Some("null")] {
        let server = TestServer::start();
        if let Some(text) = text {
            write_list(&server, text);
        }
        for path in ["/api/addons", "/gc/addons"] {
            assert_eq!(server.get(path).await.json(), json!([]), "{text:?}");
        }
    }
}

#[tokio::test]
async fn the_list_is_by_name() {
    let server = TestServer::start();
    write_list(
        &server,
        r#"{"rom-manager": {"label": "ROMs", "port": 8770}, "bios": {"label": "BIOS"}, "odd": 3}"#,
    );
    let rows = json!([{"name": "bios", "label": "BIOS"}, {"name": "odd"},
        {"name": "rom-manager", "label": "ROMs", "port": 8770}]);
    assert_eq!(server.get("/api/addons").await.json(), rows);
    assert!(is_installed(&server.app, "rom-manager") && !is_installed(&server.app, "roms"));
    let web = server.get("/api/sysinfo").await.json()["web"].clone();
    assert_eq!(web, "https://gamecore.local:8443");
}

// spec 01 §7 1
#[tokio::test]
async fn an_addon_speaks_in_its_own_name_and_never_in_that_of_gamecore() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    let news = json!({"event": "rom_uploaded", "data": {"system_id": "nes"}});
    assert_eq!(server.post("/api/addons/notify", news).await.json(), json!({"ok": true}));
    assert_eq!(&*events.try_recv().unwrap(), r#"{"event":"rom_uploaded","data":{"system_id":"nes"}}"#);
    let long = "é".repeat(65);
    for name in ["game:finished", "standby:sleep", ":", "", &long] {
        let refused = server.post("/api/addons/notify", json!({"event": name})).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused.json(), json!({"detail": "invalid event name"}));
    }
    for odd in [json!({"event": "x", "data": []}), json!({"data": {}}), json!([])] {
        let refused = server.post("/api/addons/notify", odd).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert!(events.try_recv().is_err());
    server.post("/api/addons/notify", json!({"event": "x"})).await;
    assert_eq!(&*events.try_recv().unwrap(), r#"{"event":"x","data":{}}"#);
}

// spec 01 R61
#[tokio::test]
async fn a_bad_name_starts_nothing() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    for name in ["Bad_Name", "-rf", "a.b", "..%2Fx", "a%20b", "%C3%A9"] {
        for (method, path) in [
            (Method::POST, format!("/api/addons/{name}/install")),
            (Method::POST, format!("/api/addons/{name}/update")),
            (Method::DELETE, format!("/api/addons/{name}")),
        ] {
            let refused = server.ask(method, &path, &[], Vec::new()).await;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(refused.json(), json!({"detail": "invalid addon name"}));
        }
    }
    assert!(events.try_recv().is_err());
}

// spec 01 R63
#[tokio::test]
async fn without_its_command_the_page_is_told_and_the_next_try_is_allowed() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    let list = server.get("/api/addons/available").await;
    assert_eq!(list.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(list.json()["detail"].as_str().unwrap().starts_with("gamecore-addon CLI unavailable"));
    for _ in 0..2 {
        assert_eq!(server.post("/api/addons/roms/install", Value::Null).await.status, StatusCode::OK);
        let mut next = async || {
            let frame = timeout(Duration::from_secs(10), events.recv()).await.unwrap().unwrap();
            serde_json::from_str::<Value>(&frame).unwrap()
        };
        let line = next().await["data"]["line"].as_str().unwrap().to_owned();
        assert!(line.starts_with("[ERROR] gamecore-addon CLI unavailable"), "{line}");
        let done =
            json!({"event": "addon:done", "data": {"action": "install", "name": "roms", "success": false}});
        assert_eq!(next().await, done);
    }
}
