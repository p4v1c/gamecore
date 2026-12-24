use std::fs;

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::*;
use crate::server::testing::TestServer;

fn answer(status: u16, location: Option<&str>) -> Answer {
    read(&ProbeAnswer { status, location: location.map(str::to_owned) })
}

// spec 08 R82; spec 09 R86
#[test]
fn a_page_in_place_of_nothing_is_a_sign_in_page() {
    let page = |url: &str| Answer { state: Reach::Portal, url: url.to_owned() };
    let asked = "http://connectivitycheck.gstatic.com/generate_204";
    assert_eq!(answer(204, None), Answer::without_page(Reach::Online));
    assert_eq!(answer(200, None), page(asked));
    assert_eq!(answer(302, None), page(asked));
    assert_eq!(answer(302, Some("https://hotel.example/in?a=1")), page("https://hotel.example/in?a=1"));
    assert_eq!(answer(307, Some("/login")), page("http://connectivitycheck.gstatic.com/login"));
    for strange in ["file:///etc/passwd", "gamecore://x/y", "http://", "http://a b/ --flag", "http://a/\u{7}"]
    {
        assert_eq!(answer(302, Some(strange)), page(asked), "{strange}");
    }
}

// spec 08 R82; spec 09 R86
#[tokio::test]
async fn no_network_is_offline_and_opens_nothing() {
    let server = TestServer::start();
    let mut events = server.app.events.subscribe();
    assert_eq!(announce(&server.app, "Home").await, Answer::without_page(Reach::Offline));
    let open = || server.post("/api/settings/wifi/portal/open", json!({}));
    assert_eq!(open().await.json(), json!({"ok": false, "state": "offline"}));
    server.pc().happen("internet", &json!({"status": 204})).unwrap();
    assert_eq!(open().await.json(), json!({"ok": false, "state": "online"}));
    assert!(events.try_recv().is_err());
}

// spec 08 R82; spec 09 R86; spec 09 R87
#[tokio::test]
async fn a_sign_in_page_is_announced_and_opened_in_our_own_browser() {
    let server = TestServer::start();
    let hotel = "http://192.0.2.1/login?a=b&c=\"$(id)\"";
    server.pc().happen("internet", &json!({"status": 302, "location": hotel})).unwrap();
    let mut events = server.app.events.subscribe();
    announce(&server.app, "Hotel").await;
    let event: serde_json::Value = serde_json::from_str(&events.try_recv().unwrap()).unwrap();
    assert_eq!(event, json!({"event": "wifi:portal", "data": {"ssid": "Hotel", "url": hotel}}));

    let open = || server.post("/api/settings/wifi/portal/open", json!({}));
    assert_eq!(open().await.status, StatusCode::FAILED_DEPENDENCY);
    for shell in ["GameCore", "GameCore.exe"] {
        let folder = server.app.paths.roots().root.join("shell");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(shell), "").unwrap();
        let plan = plan(&server.app, hotel).unwrap();
        assert_eq!(plan.program, folder.join(shell));
        assert_eq!(plan.args.last().unwrap(), hotel, "one argument, and the last one");
        assert!(plan.as_user && plan.pack.is_none());
        fs::remove_dir_all(&folder).unwrap();
    }
}

// spec 08 R82; spec 09 R87
#[tokio::test]
async fn a_page_of_another_site_cannot_open_it() {
    let server = TestServer::start();
    let path = "/api/settings/wifi/portal/open";
    let refused = server.ask(Method::POST, path, &[("origin", "http://hotel.example")], Vec::new()).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

// spec 09 R86
#[tokio::test]
async fn the_demonstration_goes_from_the_page_to_the_internet() {
    let server = TestServer::start();
    let demo = "/api/settings/wifi/portal/demo";
    assert_eq!(server.get(demo).await.status, StatusCode::NOT_FOUND);
    let shown = server.post("/api/settings/wifi/portal/simulate", json!({})).await.json();
    assert_eq!(shown["state"], "portal");
    assert!(shown["url"].as_str().unwrap().ends_with(demo));
    let page = String::from_utf8(server.get(demo).await.body.to_vec()).unwrap();
    assert!(page.contains(&format!("action=\"{demo}\"")));
    assert_eq!(server.post(demo, json!({})).await.status, StatusCode::OK);
    assert_eq!(server.post(demo, json!({})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(server.get(STATE_PATH).await.json(), json!({"state": "online", "url": ""}));
    assert_eq!(server.get(STATE_PATH).await.json(), json!({"state": "offline", "url": ""}));
}
