//! The routes Caddy and the sign-in page ask, and what the Caddyfile lets through.

use std::fs;

use argon2::{Algorithm, Argon2, Params, PasswordHasher, Version};
use axum::http::{Method, StatusCode};
use serde_json::json;
use tokio::sync::Mutex;

use crate::server::testing::{TestAnswer, TestServer};

const CADDYFILE: &str = include_str!("../../../install/Caddyfile");

/// Held by each test that makes real hashes. They take 64 MB and a whole processor, as in the server, where
/// they are also made one at a time.
pub static HEAVY: Mutex<()> = Mutex::const_new(());

/// Its password is `right`. The hash is a light one, whose own parameters are followed.
fn server() -> TestServer {
    let light = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(64, 1, 1, None).unwrap());
    let hash = light.hash_password(b"right").unwrap().to_string();
    let server = TestServer::start();
    let file = |name| server.app.paths.config_file(name);
    fs::write(file("auth.json"), json!({"hash": hash, "generation": 1}).to_string()).unwrap();
    fs::write(file("auth_secret"), [7; 32]).unwrap();
    server
}

async fn login(server: &TestServer, from: &str, password: &str) -> TestAnswer {
    let body = json!({"password": password}).to_string().into();
    server.ask(Method::POST, "/api/auth/login", &[("x-forwarded-for", from)], body).await
}

async fn verify(server: &TestServer, headers: &[(&str, &str)]) -> TestAnswer {
    server.ask(Method::GET, "/api/auth/verify", headers, Vec::new()).await
}

#[tokio::test]
async fn the_right_password_opens_until_it_is_changed() {
    let server = server();
    assert_eq!(verify(&server, &[]).await.status, StatusCode::UNAUTHORIZED);
    let signed_in = login(&server, "192.0.2.50", "right").await;
    let cookie = signed_in.header("set-cookie").split(';').next().unwrap().to_owned();
    for mark in ["HttpOnly", "Secure", "SameSite=lax", "Max-Age=2592000"] {
        assert!(signed_in.header("set-cookie").contains(mark), "{mark}");
    }
    let with = format!("other=1; {cookie}; last=2");
    let answer = verify(&server, &[("cookie", &with)]).await;
    assert_eq!((answer.status, answer.header("x-gc-user")), (StatusCode::NO_CONTENT, "gamecore"));

    let _heavy = HEAVY.lock().await;
    let change = json!({"current": "right", "new": "newer"});
    let changed = server.post("/api/auth/change-password", change).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(verify(&server, &[("cookie", &cookie)]).await.status, StatusCode::UNAUTHORIZED);
    let fresh = changed.header("set-cookie").split(';').next().unwrap();
    assert_eq!(verify(&server, &[("cookie", fresh)]).await.status, StatusCode::NO_CONTENT);
}

// spec 01 R15, R18
#[tokio::test]
async fn guesses_sent_together_are_counted_one_by_one() {
    let _heavy = HEAVY.lock().await;
    let server = TestServer::start();
    // The real weight: it is what this is about.
    server.app.auth.credentials.set("right", false).unwrap();
    let guesses = futures_util::future::join_all((0..20).map(|_| login(&server, "192.0.2.60", "no")));
    let ready = async {
        // One thread runs this test: were a check on it, nothing else would answer meanwhile.
        let start = std::time::Instant::now();
        server.get("/api/ready").await;
        start.elapsed()
    };
    let (guesses, waited) = tokio::join!(guesses, ready);
    let count = |status| guesses.iter().filter(|answer| answer.status == status).count();
    assert_eq!((count(StatusCode::UNAUTHORIZED), count(StatusCode::TOO_MANY_REQUESTS)), (5, 15));
    assert!(waited < std::time::Duration::from_secs(1), "{waited:?}");
    assert_eq!(login(&server, "192.0.2.61", "right").await.status, StatusCode::OK);
}

// spec 01 R17
#[tokio::test]
async fn a_body_too_long_for_a_password_is_refused() {
    let server = server();
    for path in ["/api/auth/login", "/api/auth/change-password"] {
        let answer = server.ask(Method::POST, path, &[], vec![b'x'; 16 * 1024 + 1]).await;
        assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(answer.json(), json!({"detail": "Request too large"}));
    }
}

// spec 01 R16
#[tokio::test]
async fn an_odd_body_or_a_broken_file_is_no_fault_of_the_server() {
    let server = server();
    for body in ["[]", "null", "password", "", r#"{"password": null}"#, r#"{"password": {}}"#] {
        let answer = server.ask(Method::POST, "/api/auth/login", &[], body.into()).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{body}");
        server.app.auth.attempts.lock().unwrap().forget("this PC");
    }
    fs::write(server.app.paths.config_file("auth.json"), b"\xff\xfe").unwrap();
    assert_eq!(verify(&server, &[]).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(login(&server, "192.0.2.70", "right").await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(server.get("/login").await.status, StatusCode::OK);
}

// spec 01 R19
#[tokio::test]
async fn a_pc_without_a_password_gives_nobody_a_session() {
    let server = TestServer::start();
    let answer = server.post("/api/auth/change-password", json!({"current": "", "new": "mine"})).await;
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer.json(), json!({"ok": false, "error": "auth_not_configured"}));
    assert_eq!(answer.header("set-cookie"), "");
    assert!(!server.app.paths.config_file("auth.json").exists());
    assert!(!server.app.paths.config_file("auth_secret").exists());
}

// spec 01 R20; spec 09 R57
#[tokio::test]
async fn after_the_password_only_a_page_of_this_host_opens() {
    let server = server();
    for (asked, next) in [
        ("/roms/?a=1&b=2", "%2Froms%2F%3Fa%3D1%26b%3D2"),
        ("/a-b_c.d~e", "%2Fa-b_c.d~e"),
        ("//evil.invalid", "%2F"),
        ("/\\evil.invalid", "%2F"),
        ("/\t/evil.invalid", "%2F"),
        ("https://evil.invalid", "%2F"),
    ] {
        let headers = [("accept", "text/html,*/*"), ("x-forwarded-uri", asked)];
        let answer = verify(&server, &headers).await;
        assert_eq!(answer.status, StatusCode::FOUND);
        assert_eq!(answer.header("location"), format!("/login?next={next}"), "{asked:?}");
    }
    let page = String::from_utf8(server.get("/login").await.body.to_vec()).unwrap();
    assert!(page.contains("next.origin !== location.origin"), "the page checks too");
}

#[tokio::test]
async fn the_sign_in_page_is_never_kept_and_asks_for_nothing_else() {
    let page = TestServer::start().get("/login").await;
    assert_eq!(page.header("cache-control"), "no-store");
    let text = String::from_utf8(page.body.to_vec()).unwrap();
    assert!(!text.contains("<link") && !text.contains(" src="));
}

/// The first block of the file: what is for the whole of Caddy.
fn options() -> &'static str {
    CADDYFILE.split_once("\n{\n").unwrap().1.split_once("\n}\n").unwrap().0
}

// spec 01 R22
#[test]
fn no_account_of_the_pc_reaches_the_admin_api_of_caddy() {
    let admin: Vec<_> = options().lines().filter_map(|line| line.trim().strip_prefix("admin ")).collect();
    assert_eq!(admin, ["{$GAMECORE_CADDY_ADMIN:off}"], "on its default, any program could read the key");
}

// spec 01 §2.12
#[test]
fn the_home_network_reaches_the_server_only_as_listed() {
    let (public, private) = CADDYFILE.split_once("forward_auth ").unwrap();
    let is_rule = |line: &&str| !line.trim_start().starts_with('#');
    let opened: Vec<_> = public
        .lines()
        .filter(is_rule)
        .filter_map(|line| line.trim().strip_prefix("@public path ").or(line.trim().strip_prefix("handle /")))
        .collect();
    assert_eq!(
        opened,
        ["gc/ca.crt {", "/login /login/* /api/auth/login /api/auth/logout /api/auth/verify", "gc/addons {"]
    );
    let refused = private.find("handle /api/* {\n\t\t\terror 403").unwrap();
    assert!(refused < private.find("reverse_proxy").unwrap());
}
