use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
};

use ed25519_dalek::{Signer, SigningKey};
use platform::Os;
use serde_json::json;

use super::*;
use crate::{
    foundation::config::Config,
    packs::{
        PackOrigin, pack,
        testing::{catalog, console, id},
    },
    server::testing::TestServer,
};

fn to_base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let group = |bytes: &[u8]| {
        let mut three = [0; 3];
        three[..bytes.len()].copy_from_slice(bytes);
        let number = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        let letter = |at: usize| char::from(LETTERS[(number >> (18 - 6 * at)) as usize & 63]);
        (0..4).map(|at| if at <= bytes.len() { letter(at) } else { '=' }).collect::<String>()
    };
    bytes.chunks(3).map(group).collect()
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn signed(by: &SigningKey, payload: &Value) -> Vec<u8> {
    let payload = payload.to_string();
    let signature = by.sign(payload.as_bytes()).to_bytes();
    json!({"payload": to_base64(payload.as_bytes()), "sig": to_base64(&signature)}).to_string().into_bytes()
}

/// A PC that trusts `key(1)`.
fn trusting() -> TestServer {
    let server = TestServer::start();
    let path = key_file(&server.app.paths);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, to_base64(key(1).verifying_key().as_bytes()) + "\n").unwrap();
    server
}

fn bundle(version: u64) -> Value {
    json!({"version": version, "packs": {"x": console("x", json!({"description": version.to_string()}))}})
}

fn refusal(result: Result<Summary>) -> (u16, String) {
    match result.unwrap_err() {
        Error::Refused { status, detail } => (status.as_u16(), detail),
        other => panic!("{other:?}"),
    }
}

#[test]
fn base64_is_read_strictly() {
    for bytes in [&b""[..], b"a", b"ab", b"abc", b"\xff\xfe\xfd\xfc"] {
        assert_eq!(from_base64(&to_base64(bytes)).as_deref(), Some(bytes));
    }
    for bad in ["YQ", "YQ=", "YR==", "Y===", "Y Q=", "YQ==YQ==", "====", "a-_b"] {
        assert_eq!(from_base64(bad), None, "{bad}");
    }
}

// spec 07 R8
#[test]
fn only_a_newer_bundle_signed_by_the_key_is_applied() {
    let server = trusting();
    let app = &server.app;
    let good = signed(&key(1), &bundle(2));
    let mut altered: Value = serde_json::from_slice(&good).unwrap();
    altered["payload"] = to_base64(bundle(3).to_string().as_bytes()).into();
    let mut unsigned = altered.clone();
    unsigned.as_object_mut().unwrap().remove("sig");
    let not_signed = [
        signed(&key(2), &bundle(2)),
        altered.to_string().into_bytes(),
        unsigned.to_string().into_bytes(),
        bundle(2).to_string().into_bytes(),
        b"{".to_vec(),
        signed(&key(1), &json!([1])),
    ];
    for bytes in not_signed {
        let (status, detail) = refusal(apply(app, &bytes));
        assert_eq!(status, 403);
        assert!(detail.starts_with("the catalogue was refused: "), "{detail}");
    }
    assert!(!app.paths.remote_packs().join("x").exists());

    apply(app, &good).unwrap();
    assert_eq!(pack(app, &id("x")).unwrap().description, "2");
    assert_eq!(applied_version(&app.paths).unwrap(), 2);
    let mut without_version = bundle(3);
    without_version.as_object_mut().unwrap().remove("version");
    let unusable = [
        bundle(2),
        bundle(1),
        bundle(0),
        without_version,
        json!({"version": 3}),
        json!({"version": 3, "packs": {}}),
    ];
    for payload in unusable {
        assert_eq!(refusal(apply(app, &signed(&key(1), &payload))).0, 409, "{payload}");
    }
    assert_eq!(pack(app, &id("x")).unwrap().description, "2");
    apply(app, &signed(&key(1), &bundle(3))).unwrap();
    assert_eq!(pack(app, &id("x")).unwrap().description, "3");
}

// spec 07 R8
#[test]
fn a_version_that_cannot_be_read_is_not_an_old_one() {
    let server = trusting();
    apply(&server.app, &signed(&key(1), &bundle(9))).unwrap();
    let applied = server.app.paths.remote_packs().join(APPLIED_FILE);
    fs::write(&applied, "{").unwrap();
    assert_eq!(refusal(apply(&server.app, &signed(&key(1), &bundle(2)))).0, 409);
    // A folder in the place of the file: it is there, and cannot be read.
    fs::remove_file(&applied).unwrap();
    fs::create_dir(&applied).unwrap();
    assert_eq!(refusal(apply(&server.app, &signed(&key(1), &bundle(2)))).0, 409);
    assert_eq!(pack(&server.app, &id("x")).unwrap().description, "9");
}

// spec 07 R8
#[test]
fn a_missing_or_broken_key_refuses_everything() {
    let server = trusting();
    let path = key_file(&server.app.paths);
    for broken in ["", "AAAA", "not base64"] {
        fs::write(&path, broken).unwrap();
        assert_eq!(refusal(apply(&server.app, &signed(&key(1), &bundle(2)))).0, 403);
    }
    fs::remove_file(&path).unwrap();
    assert_eq!(refusal(apply(&server.app, &signed(&key(1), &bundle(2)))).0, 403);
}

// spec 07 R5, R9
#[test]
fn a_signed_pack_is_still_data_only_and_stays_in_its_folder() {
    let server = trusting();
    let mut greedy = console("elsewhere", json!({"files": [{"src": "x", "dest": "/etc/x"}]}));
    greedy["linux"] = json!({"services": [{"unit": "x.service"}]});
    let payload = json!({"version": 1, "packs": {"x": greedy, "../y": console("y", json!({})),
        "Upper": console("upper", json!({})), "text": "no pack", "": {}}});
    let summary = apply(&server.app, &signed(&key(1), &payload)).unwrap();
    assert_eq!(
        serde_json::to_value(&summary).unwrap(),
        json!({"version": 1, "packs": ["x"], "droppedBlocks": {"x": ["files", "services"]},
            "rejected": ["", "../y", "Upper", "text"]})
    );
    let written = fs::read_dir(server.app.paths.remote_packs()).unwrap().count();
    assert_eq!(written, 2, "the pack and applied.json");
    let packs = server.app.packs.loader.packs(&server.app.paths, Os::Linux);
    let found = &packs[&id("x")];
    assert_eq!((found.origin, found.pack.label.as_str()), (PackOrigin::Remote, "elsewhere"));
    let nothing = json!({"version": 2, "packs": {"../y": {}}});
    assert_eq!(refusal(apply(&server.app, &signed(&key(1), &nothing))).0, 409);
}

// spec 07 R10
#[test]
fn the_repository_holds_no_private_key() {
    let mut names: Vec<_> =
        fs::read_dir(catalog().join("_ota")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    names.retain(|name| name != KEY_FILE);
    assert_eq!(names, ["README.md"]);
}

/// The same PC with an address.
fn at(server: &TestServer, url: &str) -> App {
    let url = url.to_owned();
    let config = Config::from(|name| (name == "GAMECORE_CATALOG_URL").then(|| url.clone()), "v1.2.3");
    App::new(server.app.paths.roots().clone(), config, server.app.machine.clone())
}

/// Answers once with these bytes.
fn serving(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/catalog.json", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let _ = client.read(&mut [0; 4096]);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = client.write_all(&[head.into_bytes(), body].concat());
    });
    url
}

#[test]
fn the_channel_is_off_without_an_address_or_a_key() {
    let server = TestServer::start();
    assert_eq!(refusal(refresh(&server.app)).0, 501);
    // Nothing listens there: with a request it would be 503.
    let (status, detail) = refusal(refresh(&at(&server, "http://127.0.0.1:9/x")));
    assert_eq!(status, 501);
    assert!(detail.starts_with("no signing key at "), "{detail}");
    assert_eq!(refusal(refresh(&at(&trusting(), "http://127.0.0.1:9/x"))).0, 503);
}

/// Section 8: the whole answer was read before its size was looked at.
#[test]
fn what_the_address_answers_is_applied_and_announced() {
    let server = trusting();
    let app = at(&server, &serving(signed(&key(1), &bundle(7))));
    let mut events = app.events.subscribe();
    assert_eq!(refresh(&app).unwrap().version, 7);
    let event: Arc<str> = events.try_recv().unwrap();
    assert!(event.contains("catalog:updated") && event.contains("\"version\":7"), "{event}");
    assert_eq!(status(&app).applied_version, 7);
    let app = at(&server, &serving(vec![b' '; usize::try_from(MAX_BYTES).unwrap() + 1]));
    assert_eq!(refusal(refresh(&app)).0, 413);
}

#[tokio::test]
async fn the_routes_of_a_pc_as_shipped() {
    let server = crate::packs::testing::shipped(Os::Linux);
    assert_eq!(
        server.get("/api/catalog/ota/status").await.json(),
        json!({"url": "", "configured": false, "trustAnchor": "", "shippedVersion": 1, "appliedVersion": 0})
    );
    let answer = server.post("/api/catalog/ota/refresh", Value::Null).await;
    assert_eq!(answer.status, 501);
    assert_eq!(
        answer.json(),
        json!({"detail": "no catalogue endpoint configured (GAMECORE_CATALOG_URL is unset)"})
    );
}
