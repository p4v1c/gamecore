//! The routes, on a temporary folder.

use std::fs;

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::server::testing::TestServer;

#[tokio::test]
async fn the_page_tells_how_much_there_is_and_empties_it() {
    let server = TestServer::start();
    let folder = server.app.paths.logs().join("update");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("update.log"), "12345").unwrap();
    fs::write(folder.join("empty.log"), "").unwrap();
    let usage = json!({"files": 1, "bytes": 5});
    assert_eq!(server.get("/api/logs").await.json(), usage);
    let freed = server.ask(Method::DELETE, "/api/logs", &[], Vec::new()).await;
    assert_eq!(freed.json(), json!({"ok": true, "freed": usage}));
    assert_eq!(server.get("/api/logs").await.json(), json!({"files": 0, "bytes": 0}));
}

#[tokio::test]
async fn a_report_of_the_interface_has_a_limit() {
    let server = TestServer::start();
    for (report, status) in [
        (json!({"message": "é".repeat(2000), "source": "é".repeat(300)}), StatusCode::OK),
        (json!({"message": "x".repeat(2001)}), StatusCode::UNPROCESSABLE_ENTITY),
        (json!({"message": "x", "source": "x".repeat(301)}), StatusCode::UNPROCESSABLE_ENTITY),
        (json!({"source": "home.js"}), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        assert_eq!(server.post("/api/logs/ui", report).await.status, status);
    }
}
