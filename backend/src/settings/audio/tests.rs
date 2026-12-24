//! The routes, on a temporary folder and a fake PC.

use axum::http::StatusCode;
use serde_json::json;

use super::clamp_percent;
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
