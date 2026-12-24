use axum::http::StatusCode;
use platform::Os;
use serde_json::json;

use super::*;
use crate::server::testing::TestServer;

// spec 02 R48, R49
#[tokio::test]
async fn a_disk_in_use_says_why_and_keeps_its_link() {
    let server = TestServer::on(Os::Windows);
    let live = server.app.machine.disks.list().unwrap();
    watch::start(&server.app, live).await;
    let link = server.app.paths.volumes().join("roms-disk");
    assert!(platform::files::is_link(&link));

    server.pc().refuse("disk ejects", true);
    let answer = server.post("/api/storage/unmount", json!({"device": "r:"})).await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    let words = "R: is busy: a program is using it. Close what is reading it, then eject again.";
    assert_eq!(answer.json(), json!({"detail": words}));
    assert!(platform::files::is_link(&link));

    server.pc().refuse("disk ejects", false);
    let answer = server.post("/api/storage/unmount", json!({"device": "R:"})).await;
    assert_eq!(answer.json(), json!({"ok": true, "detail": "Safe to unplug"}));
    assert!(!platform::files::is_link(&link));
    let answer = server.post("/api/storage/unmount", json!({"device": "R:"})).await;
    assert_eq!(answer.json(), json!({"ok": true, "detail": "not mounted"}));
}

// spec 02 R49
#[tokio::test]
async fn a_disk_is_named_by_its_device_and_one_that_left_is_a_404() {
    let server = TestServer::start();
    server.pc().happen("disk-pulled", &json!(null)).unwrap();
    for (route, device) in [("mount", "/dev/sdx1"), ("unmount", "0"), ("unmount", "/dev/SDY1")] {
        let answer = server.post(&format!("/api/storage/{route}"), json!({"device": device})).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{device}");
        assert_eq!(answer.json(), json!({"detail": format!("{device} is not attached")}));
    }
    assert!(server.pc().calls().is_empty());
}

#[tokio::test]
async fn the_page_shows_each_disk_and_what_it_is_worth_for_saves() {
    let server = TestServer::start();
    let volumes = server.get("/api/storage/volumes").await.json();
    let (first, second) = (&volumes["volumes"][0], &volumes["volumes"][1]);
    assert_eq!((&first["slug"], &first["mounted"]), (&json!("roms-disk"), &json!(true)));
    assert_eq!(first["keeps_permissions"], json!(false));
    assert!(first["saves_warning"].as_str().unwrap().contains("POSIX"));
    assert_eq!((&second["slug"], &second["mountpoint"]), (&json!("disk-11112222-3333"), &json!("")));
    assert_eq!((&second["keeps_permissions"], &second["saves_warning"]), (&json!(true), &json!("")));

    server.pc().refuse("disks", true);
    assert_eq!(server.get("/api/storage/volumes").await.json(), json!({"ok": true, "volumes": []}));
}

#[tokio::test]
async fn a_mount_that_fails_gives_the_words_of_the_system() {
    let server = TestServer::start();
    let answer = server.post("/api/storage/mount", json!({"device": "/dev/sdy1"})).await;
    assert!(answer.json()["detail"].as_str().unwrap().starts_with("Mounted /dev/sdy1 at "));
    assert_eq!(server.pc().calls(), ["disks: mount /dev/sdy1"]);
    let refused = DiskError::Refused("Error mounting: wrong fs type".into());
    assert_eq!(words(&refused, "/dev/sdy1"), "Error mounting: wrong fs type");
    assert_eq!(words(&DiskError::NotEjectable, "E:"), "E: is not a disk Windows can eject");
}
