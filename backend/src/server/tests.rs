//! The server as a client sees it, before any feature.

use std::{fs, time::Duration};

use axum::http::{Method, StatusCode};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async, tungstenite::client::IntoClientRequest,
};

use super::testing::TestServer;
use crate::{App, boot, foundation::Event};

const SOON: Duration = Duration::from_secs(10);

fn refusal(status: u16, detail: &str) -> (StatusCode, Value) {
    (StatusCode::from_u16(status).unwrap(), json!({"detail": detail}))
}

async fn ask(server: &TestServer, method: Method, path: &str) -> (StatusCode, Value) {
    let answer = server.ask(method, path, &[], Vec::new()).await;
    (answer.status, answer.json())
}

// spec 01 §2.1
#[tokio::test]
async fn an_unknown_address_is_a_404_and_never_the_interface() {
    let server = TestServer::start();
    let page = server.app.paths.interface();
    fs::create_dir_all(&page).unwrap();
    fs::write(page.join("index.html"), "<html>").unwrap();
    let not_found = refusal(404, "Not Found");
    assert_eq!(ask(&server, Method::GET, "/api/nothing").await, not_found);
    assert_eq!(ask(&server, Method::GET, "/nothing/here").await, not_found);
    // Known, but only for a POST.
    assert_eq!(ask(&server, Method::GET, "/api/games/kill").await, not_found);
    let not_allowed = refusal(405, "Method Not Allowed");
    assert_eq!(ask(&server, Method::POST, "/api/nothing").await, not_allowed);
    assert_eq!(ask(&server, Method::DELETE, "/api/settings/audio").await, not_allowed);
}

// spec 01 §2.1
#[tokio::test]
async fn what_axum_refuses_by_itself_is_answered_like_the_rest() {
    let server = TestServer::start();
    let large = vec![b' '; 3 * 1024 * 1024];
    let answer = server.ask(Method::POST, "/api/settings/audio/volume", &[], large).await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(answer.json()["detail"].is_string());
    assert_eq!(ask(&server, Method::GET, "/covers/%FF").await, refusal(404, "Not Found"));
}

// spec 01 R5, R6, R7
#[tokio::test]
async fn the_guard_stands_before_every_route() {
    let server = TestServer::start();
    let refused = refusal(403, "cross-origin request refused");
    let evil = [("origin", "https://evil.example")];
    for path in ["/api/games/kill", "/api/nothing"] {
        let answer = server.ask(Method::POST, path, &evil, Vec::new()).await;
        assert_eq!((answer.status, answer.json()), refused);
    }
    let read = server.ask(Method::GET, "/api/settings/audio", &evil, Vec::new()).await;
    assert_eq!(read.status, StatusCode::OK);
}

// spec 01 R38
#[tokio::test]
async fn the_server_is_ready_once_the_database_is_open() {
    let server = TestServer::start();
    let answer = server.get("/api/ready").await;
    assert_eq!(
        (answer.status, &answer.json()["state"]),
        (StatusCode::SERVICE_UNAVAILABLE, &json!("starting"))
    );
    boot::prepare(&server.app).await.unwrap();
    let answer = server.get("/api/ready").await;
    assert_eq!((answer.status, &answer.json()["ready"]), (StatusCode::OK, &json!(true)));
}

// spec 01 R38
#[tokio::test]
async fn a_database_that_cannot_be_opened_stops_the_start() {
    let server = TestServer::start();
    fs::create_dir(server.app.paths.config_file("playtime.db")).unwrap();
    assert!(boot::prepare(&server.app).await.is_err());
    assert_eq!(server.get("/api/ready").await.json()["steps"]["database"], "failed");
}

// spec 01 R41, R42
#[tokio::test]
async fn files_are_sent_with_what_a_browser_may_keep() {
    let server = TestServer::start();
    let page = server.app.paths.interface();
    fs::create_dir_all(page.join("assets")).unwrap();
    for name in ["index.html", "cover.html", "overlay.html"] {
        fs::write(page.join(name), format!("<html>{name}")).unwrap();
    }
    fs::write(page.join("assets/index-B1xY_9-a.js"), "run()").unwrap();
    let cover = server.app.paths.covers().join("Pokémon - Sapphire.png");
    fs::write(&cover, "0123456789").unwrap();

    for (path, name) in
        [("/", "index"), ("/index.html", "index"), ("/cover", "cover"), ("/overlay", "overlay")]
    {
        let answer = server.get(path).await;
        assert_eq!(
            (&answer.body[..], answer.header("cache-control")),
            (format!("<html>{name}.html").as_bytes(), "no-store"),
            "{path}"
        );
        assert_eq!(answer.header("content-type"), "text/html; charset=utf-8");
    }
    let script = server.get("/assets/index-B1xY_9-a.js").await;
    assert_eq!(script.header("cache-control"), "public, max-age=31536000, immutable");
    assert_eq!(script.header("content-type"), "text/javascript; charset=utf-8");

    let path = "/covers/Pok%C3%A9mon%20-%20Sapphire.png";
    let first = server.get(path).await;
    assert_eq!((&first.body[..], first.header("cache-control")), (&b"0123456789"[..], "no-cache"));
    for held in
        [("if-none-match", first.header("etag")), ("if-modified-since", first.header("last-modified"))]
    {
        let again = server.ask(Method::GET, path, &[held], Vec::new()).await;
        assert_eq!((again.status, again.body.len()), (StatusCode::NOT_MODIFIED, 0), "{held:?}");
    }
    let part = server.ask(Method::GET, path, &[("range", "bytes=2-4")], Vec::new()).await;
    assert_eq!((part.status, &part.body[..]), (StatusCode::PARTIAL_CONTENT, &b"234"[..]));
    assert_eq!(part.header("content-range"), "bytes 2-4/10");
}

// spec 01 R44
#[tokio::test]
async fn a_theme_is_never_answered_unchanged() {
    let server = TestServer::start();
    let theme = server.app.paths.themes().join("shelf");
    fs::create_dir(&theme).unwrap();
    fs::write(theme.join("index.js"), "x").unwrap();
    let first = server.get("/themes/shelf/index.js").await;
    let held =
        [("if-none-match", first.header("etag")), ("if-modified-since", first.header("last-modified"))];
    let again = server.ask(Method::GET, "/themes/shelf/index.js", &held, Vec::new()).await;
    assert_eq!((again.status, again.header("cache-control")), (StatusCode::OK, "no-store, must-revalidate"));
}

#[tokio::test]
async fn no_address_leaves_the_folder_it_is_served_from() {
    let server = TestServer::start();
    fs::write(server.app.paths.config_file("auth.json"), "secret").unwrap();
    for path in [
        "/themes/../auth.json",
        "/themes/%2e%2e/auth.json",
        "/themes/..%2fauth.json",
        "/covers//etc/hostname",
        "/covers/%2Fetc%2Fhostname",
        "/covers/%00",
        "/..%2f..%2fdata%2fconfig%2fauth.json",
    ] {
        assert_eq!(server.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The server on a port the system chose.
async fn listen(app: &App) -> String {
    let listener = super::listen(0).await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(super::serve(listener, app.clone()));
    address
}

async fn next(client: &mut Client) -> Value {
    loop {
        let message = timeout(SOON, client.next()).await.unwrap().unwrap().unwrap();
        if message.is_text() {
            return serde_json::from_str(message.to_text().unwrap()).unwrap();
        }
    }
}

/// A client that has already been told where things are.
async fn connect(address: &str) -> Client {
    let (mut client, _) = connect_async(format!("ws://{address}/ws")).await.unwrap();
    // spec 01 R10, R11
    assert_eq!(next(&mut client).await, json!({"event": "game:running", "data": {}}));
    assert_eq!(next(&mut client).await["event"], "discord:state");
    client
}

// spec 01 R10, R11, R12; spec 05 R40
#[tokio::test]
async fn a_client_is_told_the_state_then_every_event_in_order() {
    let server = TestServer::start();
    let mut client = connect(&listen(&server.app).await).await;
    for resumes in 0..50 {
        server.app.events.send(&Event::PowerResumed { resumes });
    }
    for resumes in 0..50 {
        assert_eq!(next(&mut client).await["data"]["resumes"], resumes);
    }
}

// spec 01 R9
#[tokio::test]
async fn a_client_that_connects_during_a_broadcast_misses_nothing() {
    let server = TestServer::start();
    let address = listen(&server.app).await;
    let events = server.app.clone();
    let sender = tokio::spawn(async move {
        for resumes in 0..u64::MAX {
            events.events.send(&Event::PowerResumed { resumes });
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    for _ in 0..20 {
        let mut client = connect(&address).await;
        let first = next(&mut client).await["data"]["resumes"].as_u64().unwrap();
        for resumes in first + 1..first + 4 {
            assert_eq!(next(&mut client).await["data"]["resumes"], resumes);
        }
    }
    sender.abort();
}

// spec 01 R36
#[tokio::test]
async fn a_broken_grid_is_an_error_that_names_its_file() {
    let server = TestServer::start();
    let file = server.app.paths.config_file("systems.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, "[{,").unwrap();
    let answer = server.get("/api/systems").await;
    assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(answer.json()["detail"].as_str().unwrap().contains("systems.json"));
}

// spec 01 R7
#[tokio::test]
async fn a_socket_of_another_site_is_refused() {
    let server = TestServer::start();
    let address = listen(&server.app).await;
    let mut request = format!("ws://{address}/ws").into_client_request().unwrap();
    request.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
    assert!(connect_async(request).await.is_err());
}

// spec 01 R8; spec 05 R41
#[tokio::test]
async fn a_client_that_stops_reading_is_dropped_and_the_others_do_not_wait() {
    let server = TestServer::start();
    let address = listen(&server.app).await;
    let mut stuck = TcpStream::connect(&address).await.unwrap();
    let hello = format!(
        "GET /ws HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    stuck.write_all(hello.as_bytes()).await.unwrap();
    let mut client = connect(&address).await;
    timeout(SOON, async {
        while server.app.events.listeners() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    // More than the buffers of the system hold.
    let line = "x".repeat(1024 * 1024);
    for _ in 0..20 {
        server.app.events.send(&Event::UpdateLog { line: line.clone() });
        let told = timeout(Duration::from_millis(1500), next(&mut client)).await.unwrap();
        assert_eq!(told["event"], "update:log");
    }
    timeout(SOON, async {
        while server.app.events.listeners() > 1 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the stuck client should be closed");
}

#[cfg(feature = "fake")]
#[tokio::test]
async fn the_fake_pc_can_be_made_to_do_things() {
    let server = TestServer::start();
    let what = server.get("/api/dev").await.json();
    assert_eq!(what["events"]["pad-button"], json!({"pad": 1, "button": "south", "down": true}));
    for (name, body) in what["events"].as_object().unwrap() {
        let answer = server.post(&format!("/api/dev/{name}"), body.clone()).await;
        assert_eq!(answer.status, StatusCode::OK, "{name} does not take its own example");
    }
    for refuses in [true, false] {
        server.post("/api/dev/refuse", json!({"concern": "audio", "refuses": refuses})).await;
        assert_eq!(server.app.machine.audio.set_volume(5).is_err(), refuses);
    }
    assert_eq!(ask(&server, Method::POST, "/api/dev/earthquake").await.0, StatusCode::NOT_FOUND);
}
