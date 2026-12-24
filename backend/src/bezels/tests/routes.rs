use std::fs;

use axum::http::{Method, StatusCode};
use platform::{Os, files};
use serde_json::{Value, json};

use super::{USUAL, png, write};
use crate::server::testing::{TestAnswer, TestServer};

fn detail(answer: &TestAnswer) -> (u16, String) {
    let detail = answer.json()["detail"].as_str().unwrap_or_default().to_owned();
    (answer.status.as_u16(), detail)
}

async fn ask(server: &TestServer, method: Method, path: &str, body: Value) -> TestAnswer {
    server.ask(method, path, &[], body.to_string().into()).await
}

async fn upload(server: &TestServer, path: &str, kind: &str, file: &[u8]) -> TestAnswer {
    let mut body = format!(
        "--edge\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\nContent-Type: {kind}\r\n\r\n"
    )
    .into_bytes();
    body.extend(file);
    body.extend(b"\r\n--edge--\r\n");
    let form = [("content-type", "multipart/form-data; boundary=edge")];
    server.ask(Method::POST, path, &form, body).await
}

const EVERY: [(Method, &str); 11] = [
    (Method::GET, "resolve/{id}"),
    (Method::GET, "choices/{id}"),
    (Method::PUT, "choices/{id}"),
    (Method::POST, "measured/{id}"),
    (Method::POST, "packs/{id}"),
    (Method::GET, "{id}"),
    (Method::POST, "{id}"),
    (Method::DELETE, "{id}"),
    (Method::GET, "{id}/slots"),
    (Method::POST, "{id}/consoles/gb"),
    (Method::DELETE, "{id}/consoles/gb"),
];

// spec 05 R71
#[tokio::test]
async fn no_address_leaves_the_folder() {
    let server = TestServer::start();
    fs::write(server.app.paths.overlays().with_extension("png"), png(USUAL)).unwrap();
    for (method, path) in EVERY {
        for bad in ["..%2Foverlays", "..%5Cnes", "%2E%2E", ".hidden", "a%20b"] {
            let path = format!("/api/overlays/{}", path.replace("{id}", bad));
            let answer = ask(&server, method.clone(), &path, json!({})).await;
            assert_eq!(detail(&answer), (400, "Invalid system id".to_owned()), "{method} {path}");
        }
    }
    assert!(server.app.paths.overlays().with_extension("png").exists());
}

#[tokio::test]
async fn a_pc_without_bezels_has_none_of_these_addresses() {
    let server = TestServer::on(Os::Windows);
    for (method, path) in EVERY {
        let path = format!("/api/overlays/{}", path.replace("{id}", "nes"));
        let answer = ask(&server, method, &path, json!({})).await;
        assert_eq!(detail(&answer), (404, "Not Found".to_owned()), "{path}");
    }
}

#[tokio::test]
async fn a_choice_is_kept_for_the_game_and_forgotten_with_automatic() {
    let server = TestServer::start();
    let overlays = server.app.paths.overlays();
    write(&overlays, "nes.png", png(USUAL));
    let put = |rom: &str, choice: Value| {
        let body = json!({"rom": rom, "choice": choice});
        let server = &server;
        async move { ask(server, Method::PUT, "/api/overlays/choices/nes", body).await }
    };
    let chosen = put("Blue Quest (USA).nes", json!("nes.png")).await.json();
    assert_eq!((&chosen["current"], &chosen["resolved"]["source"]), (&json!("nes.png"), &json!("chosen")));
    // Another dump of the same game.
    let read = server.get("/api/overlays/choices/nes?rom=folder%2FBlue%20Quest%20(Europe).zip").await.json();
    assert_eq!((&read["rom"], &read["current"]), (&json!("Blue Quest (Europe).zip"), &json!("nes.png")));

    put("Blue Quest (USA).nes", Value::Null).await;
    let file = fs::read_to_string(server.app.paths.config_file("bezel-choices.json")).unwrap();
    assert_eq!(file.trim(), "{}");

    assert_eq!(detail(&put("", json!("off")).await).1, "A choice belongs to a game");
    assert_eq!(detail(&put("..", json!("off")).await).1, "A choice belongs to a game");
    // Its name leaves no identity: it would be shared by every such game.
    assert_eq!(detail(&put("(USA).nes", json!("off")).await).1, "A choice belongs to a game");
    let gone = put("Blue Quest.nes", json!("../nes.png")).await;
    assert_eq!(detail(&gone), (404, "No such bezel for this game".to_owned()));
}

// spec 05 R71
#[tokio::test]
async fn a_refused_picture_does_not_destroy_the_present_one() {
    let server = TestServer::start();
    let file = server.app.paths.overlays().join("nes.png");
    let first = png(USUAL);
    let answer = upload(&server, "/api/overlays/nes", "image/png", &first).await;
    let hole = json!({"x": 24, "y": 0, "w": 144, "h": 108, "frame_w": 192, "frame_h": 108});
    let expected = json!({"ok": true, "path": file, "size": first.len(), "hole": hole});
    assert_eq!((answer.status, answer.json()), (StatusCode::OK, expected));

    let opaque = png(platform::Rect { x: 0, y: 0, w: 0, h: 0 });
    let jpeg = b"\xff\xd8\xff\xe0 a photo".to_vec();
    let mut large = first.clone();
    large.resize(10 * 1024 * 1024 + 1, 0);
    let mut far_too_large = first.clone();
    far_too_large.resize(12 * 1024 * 1024, 0);
    for (kind, bytes, status, words) in [
        ("image/jpeg", &jpeg, 400, "Only PNG images are accepted"),
        ("image/png", &jpeg, 400, "File content is not a PNG image"),
        ("image/png", &Vec::new(), 400, "Empty file"),
        ("image/png", &large, 413, "Overlay exceeds 10 MB limit"),
        ("image/png", &far_too_large, 413, "Overlay exceeds 10 MB limit"),
        ("image/png", &opaque, 422, "A bezel needs a transparent area"),
        ("image/png", &first[..200].to_vec(), 422, "A bezel needs a transparent area"),
    ] {
        let (refused, detail) = detail(&upload(&server, "/api/overlays/nes", kind, bytes).await);
        assert!(refused == status && detail.starts_with(words), "{refused} {detail}");
        assert_eq!(fs::read(&file).unwrap(), first);
    }
    assert_eq!(fs::read_dir(server.app.paths.overlays()).unwrap().count(), 1, "nothing is left behind");
    let no_file = server.post("/api/overlays/nes", json!({})).await;
    let (status, words) = detail(&no_file);
    assert!(status == 422 && words.starts_with("The request is not understood"), "{status} {words}");
}

#[tokio::test]
async fn a_picture_is_read_and_deleted() {
    let server = TestServer::start();
    let none = server.get("/api/overlays/nes").await;
    assert_eq!(detail(&none), (404, "No overlay for this system".to_owned()));
    upload(&server, "/api/overlays/nes", "image/png", &png(USUAL)).await;
    let read = server.get("/api/overlays/nes").await;
    assert_eq!((read.header("content-type"), &read.body[..]), ("image/png", &png(USUAL)[..]));
    let answers = [
        ask(&server, Method::DELETE, "/api/overlays/nes", Value::Null).await,
        ask(&server, Method::DELETE, "/api/overlays/nes", Value::Null).await,
    ];
    assert_eq!(answers[0].json(), json!({"ok": true}));
    assert_eq!(detail(&answers[1]), (404, "No overlay to delete".to_owned()));
}

#[tokio::test]
async fn a_new_picture_under_the_same_name_is_measured_again() {
    let server = TestServer::start();
    upload(&server, "/api/overlays/nes", "image/png", &png(USUAL)).await;
    let hole = async || server.get("/api/overlays/resolve/nes?rom=a.nes").await.json()["hole"]["x"].clone();
    assert_eq!(hole().await, 240);
    let other = png(platform::Rect { x: 30, y: 0, w: 99, h: 108 });
    upload(&server, "/api/overlays/nes", "image/png", &other).await;
    assert_eq!(hole().await, 300);
}

// spec 05 R71
#[tokio::test]
async fn a_pack_comes_from_the_folder_of_an_addon_only() {
    let server = TestServer::start();
    let addons = server.app.paths.addons();
    write(&addons, "bezels/pack/Blue Quest.png", png(USUAL));
    write(&addons, "bezels/pack/Red Quest.PNG", png(USUAL));
    write(&addons, "bezels/pack/readme.txt", "hello");
    write(&addons, "bezels/pack/folder.png/inside.png", png(USUAL));
    write(&addons, "bezels/pack/huge.png", vec![0; 10 * 1024 * 1024 + 1]);
    // What a power cut left of the last install.
    let unfinished = server.app.paths.overlays().join("nes/.1-0.gamecore-tmp");
    write(&server.app.paths.overlays(), "nes/.1-0.gamecore-tmp", "half");
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    fs::File::options().write(true).open(&unfinished).unwrap().set_modified(long_ago).unwrap();
    let secret = server.app.paths.config_file("secret.png");
    fs::write(&secret, "secret").unwrap();
    files::link_dir(&addons.join("bezels/way out"), &server.app.paths.config()).unwrap();
    // As an archive brings one. Windows lets few accounts make a link to a file.
    let mut archive = tar::Builder::new(Vec::new());
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    archive.append_link(&mut link, "link.png", &secret).unwrap();
    let archive = archive.into_inner().unwrap();
    let is_linked = tar::Archive::new(&archive[..]).unpack(addons.join("bezels/pack")).is_ok();

    let install = async |source: String| {
        ask(&server, Method::POST, "/api/overlays/packs/nes", json!({"source": source})).await
    };
    let inside = |name: &str| addons.join(name).to_string_lossy().into_owned();
    let skipped = 3 + u32::from(is_linked);
    let answer = install(inside("bezels/pack")).await;
    assert_eq!(answer.json(), json!({"system_id": "nes", "installed": 2, "skipped": skipped}));
    let installed = fs::read_dir(server.app.paths.overlays().join("nes")).unwrap();
    assert_eq!(installed.count(), 2);

    let outside = (400, "A pack is installed from an addon's own directory".to_owned());
    for source in ["../config", "bezels/../../config", "bezels/way out", "absent"] {
        assert_eq!(detail(&install(inside(source)).await), outside, "{source}");
    }
    assert_eq!(detail(&install("/etc".to_owned()).await), outside);
    let file = install(inside("bezels/pack/readme.txt")).await;
    assert_eq!(detail(&file), (400, "Not a directory".to_owned()));
}

// spec 05 R69
#[tokio::test]
async fn a_measure_is_believed_when_it_looks_like_a_game() {
    let server = TestServer::start();
    let announced = json!({"x": 240, "y": 0, "w": 1440, "h": 1080});
    let send = async |measured: Value, window: Value, console: Value| {
        let body =
            json!({"announced": announced, "measured": measured, "window": window, "console": console});
        server.post("/api/overlays/measured/nes", body).await
    };
    let full_hd = json!({"w": 1920, "h": 1080});
    let seen = json!({"x": 280.9, "y": 0, "w": 1360, "h": 1080});
    let logo = json!({"x": 900, "y": 500, "w": 120, "h": 80});
    let reason = async |answer: TestAnswer| answer.json()["reason"].clone();
    assert_eq!(reason(send(logo, full_hd.clone(), Value::Null).await).await, "implausible");
    assert_eq!(reason(send(announced.clone(), full_hd.clone(), json!("")).await).await, "within tolerance");
    let unknown = send(seen.clone(), full_hd.clone(), json!("../x")).await;
    assert_eq!(detail(&unknown), (400, "No such console for this system".to_owned()));
    for (measured, window) in [
        (json!({"x": 1}), full_hd.clone()),
        (json!({"x": 1, "y": 1, "w": "a", "h": 1}), full_hd.clone()),
        (json!({"x": 1, "y": 1, "w": 1e300, "h": 1}), full_hd.clone()),
        (seen.clone(), json!({"w": 0, "h": 0})),
    ] {
        assert_eq!(
            detail(&send(measured, window, Value::Null).await),
            (400, "Malformed measurement".to_owned())
        );
    }
    assert!(!server.app.paths.config_file("bezel-corrections.json").exists());

    assert_eq!(send(seen, full_hd, Value::Null).await.json()["applied"], true);
    let file = fs::read(server.app.paths.config_file("bezel-corrections.json")).unwrap();
    let expected = json!({"nes@4:3": {"x": 280, "y": 0, "w": 1360, "h": 1080}});
    assert_eq!(serde_json::from_slice::<Value>(&file).unwrap(), expected);
}
