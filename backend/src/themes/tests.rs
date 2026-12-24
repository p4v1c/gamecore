//! Themes on a temporary folder: which are offered, which is on, what is refused.

use std::fs;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{SDK_VERSION, active, manifest, shipped};
use crate::{profiles, server::testing::TestServer};

fn add(server: &TestServer, folder: &str, change: Value) {
    let path = server.app.paths.themes().join(folder);
    fs::create_dir_all(path.join("assets")).unwrap();
    for file in ["index.js", "theme.css", "assets/move.wav"] {
        fs::write(path.join(file), "x").unwrap();
    }
    let mut manifest = json!({"id": folder, "name": folder, "version": "1.0.0", "api": SDK_VERSION,
        "provides": ["splash", "shell"]});
    for (key, value) in change.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    fs::write(path.join("theme.json"), manifest.to_string()).unwrap();
}

async fn put_on(server: &TestServer, id: Value) -> (StatusCode, Value) {
    let answer = server.post("/api/themes/active", json!({"id": id})).await;
    (answer.status, answer.json())
}

/// What the page is told of this theme.
async fn shown(change: Value) -> Value {
    let server = TestServer::start();
    add(&server, "beach", change);
    server.get("/api/themes").await.json()["themes"][0].clone()
}

#[tokio::test]
async fn a_theme_that_says_only_what_it_must_keeps_everything_of_the_interface() {
    let theme = shown(json!({})).await;
    // spec 01 R58
    for key in ["schedule", "home", "launch", "sounds", "settings", "preview"] {
        assert_eq!(theme[key], Value::Null, "{key}");
    }
    assert_eq!((&theme["entry"], &theme["styles"]), (&json!("index.js"), &json!("theme.css")));
    assert_eq!((&theme["compatible"], &theme["warnings"]), (&json!(true), &json!([])));
}

// spec 01 R58
#[tokio::test]
async fn a_bad_optional_field_is_left_out_alone() {
    for (field, written, kept) in [
        (
            "home",
            json!({"cols": 5, "rows": 1, "paged": false}),
            json!({"cols": 5, "rows": 1, "paged": false}),
        ),
        ("home", json!({"cols": 0, "rows": 2, "paged": "no"}), json!({"rows": 2})),
        ("home", json!({"cols": 17, "rows": true, "paged": true}), Value::Null),
        ("home", json!({"cols": 2.5}), Value::Null),
        ("home", json!([5, 2]), Value::Null),
        ("launch", json!({"ms": 0}), json!({"ms": 0})),
        ("launch", json!({"ms": 5000}), json!({"ms": 5000})),
        ("launch", json!({"ms": 5001}), Value::Null),
        ("launch", json!({"ms": true}), Value::Null),
        ("launch", json!({"ms": -1}), Value::Null),
        ("launch", json!(900), Value::Null),
        ("settings", json!({"pages": ["wifi", 3, "../x", "Audio"]}), json!({"pages": ["wifi"]})),
        ("settings", json!({"pages": []}), json!({"pages": []})),
        ("settings", json!({"pages": "wifi"}), Value::Null),
        ("settings", json!({}), Value::Null),
        ("schedule", json!({"night": [20, 7]}), json!({"night": [20, 7]})),
        ("styles", json!(null), Value::Null),
        ("styles", json!("missing.css"), Value::Null),
        ("version", json!(2), json!("2")),
        ("api", json!("9"), json!(9)),
    ] {
        let theme = shown(json!({field: written})).await;
        assert_eq!(theme[field], kept, "{field}: {written}");
        assert_eq!(theme["compatible"], true);
    }
}

// spec 01 R59
#[tokio::test]
async fn a_theme_names_only_files_of_its_folder() {
    let server = TestServer::start();
    let secret = server.app.paths.config_file("secret.js");
    fs::write(&secret, "x").unwrap();
    add(&server, "other", json!({}));
    let outside = ["../../secret.js", "../other/index.js", "assets/../../other/index.js", r"assets\move.wav"];
    let absolute = secret.to_str().unwrap();
    for name in outside.into_iter().chain([absolute, "C:secret.js", "assets", "", "missing.wav"]) {
        add(
            &server,
            "beach",
            json!({"sounds": {"move": name, "ok": "assets/move.wav", "Bad Name": "index.js"},
            "styles": name, "preview": name}),
        );
        let theme = manifest::read(&server.app.paths.themes().join("beach")).unwrap();
        assert_eq!(theme.sounds, Some(json!({"ok": "assets/move.wav"})), "{name}");
        assert_eq!((theme.styles, theme.preview), (None, None), "{name}");
        // The module the interface runs: without it there is no theme.
        add(&server, "beach", json!({"entry": name}));
        assert_eq!(manifest::read(&server.app.paths.themes().join("beach")), None, "{name}");
    }
}

#[test]
fn a_link_does_not_lead_out_of_the_folder() {
    let server = TestServer::start();
    add(&server, "beach", json!({"sounds": {"move": "out/index.js"}}));
    add(&server, "other", json!({}));
    let themes = server.app.paths.themes();
    platform::files::link_dir(&themes.join("beach/out"), &themes.join("other")).unwrap();
    assert_eq!(manifest::read(&themes.join("beach")).unwrap().sounds, None);
}

// spec 01 R60
#[tokio::test]
async fn only_what_can_be_loaded_is_offered_in_order() {
    let server = TestServer::start();
    add(&server, "shelf", json!({}));
    add(&server, "beach", json!({}));
    add(&server, "_skeleton", json!({}));
    add(&server, ".hidden", json!({}));
    add(&server, "renamed", json!({"id": "beach"}));
    add(&server, "nothing", json!({"provides": "shell"}));
    add(&server, "undated", json!({"api": "soon"}));
    fs::write(server.app.paths.themes().join("notes.txt"), "x").unwrap();
    fs::create_dir(server.app.paths.themes().join("empty")).unwrap();
    fs::create_dir(server.app.paths.themes().join("torn")).unwrap();
    fs::write(server.app.paths.themes().join("torn/theme.json"), "{ torn").unwrap();
    let answer = server.get("/api/themes").await.json();
    let names: Vec<_> = answer["themes"].as_array().unwrap().iter().map(|theme| &theme["id"]).collect();
    assert_eq!(names, ["beach", "shelf"]);
    assert_eq!((&answer["sdk_version"], &answer["active"]), (&json!(12), &json!("shelf")));
}

// spec 01 R56
#[tokio::test]
async fn a_theme_that_cannot_be_used_is_refused_with_the_reason() {
    let server = TestServer::start();
    add(&server, "beach", json!({}));
    add(&server, "half", json!({"provides": ["shell", "menu"]}));
    add(&server, "future", json!({"api": SDK_VERSION + 1}));
    assert_eq!(put_on(&server, json!("beach")).await.0, StatusCode::OK);
    let mut events = server.app.events.subscribe();
    for (id, status, detail) in [
        (
            "half",
            400,
            "half cannot be used: unknown surface(s) ignored: menu; \
            incomplete: does not provide splash.",
        ),
        ("future", 400, "future needs a newer GameCore. Update GameCore, then try again."),
        ("nobody", 404, "no such theme"),
        ("../beach", 400, "invalid theme id"),
        ("_skeleton", 400, "invalid theme id"),
        ("", 400, "invalid theme id"),
    ] {
        let (answered, body) = put_on(&server, json!(id)).await;
        assert_eq!((answered.as_u16(), &body["detail"]), (status, &json!(detail)), "{id}");
    }
    assert_eq!(active(&server.app), Some("beach".to_owned()));
    assert!(events.try_recv().is_err(), "nobody is told of a refusal");
}

// spec 01 R54, R55
#[tokio::test]
async fn nobody_chose_and_the_built_in_look_was_chosen_are_two_things() {
    let server = TestServer::start();
    assert_eq!(active(&server.app), None, "the theme we ship is not there");
    add(&server, "shelf", json!({"provides": ["shell"]}));
    assert_eq!(shipped(&server.app), None, "there, and does not load");
    add(&server, "shelf", json!({}));
    assert_eq!(active(&server.app), Some("shelf".to_owned()));

    let mut events = server.app.events.subscribe();
    let answer = put_on(&server, Value::Null).await;
    assert_eq!(answer, (StatusCode::OK, json!({"ok": true, "active": null})));
    assert_eq!(&*events.try_recv().unwrap(), r#"{"event":"theme:changed","data":{"active":null}}"#);
    assert_eq!(active(&server.app), None);
    // As the present edition wrote it, and read by a server that has just started.
    let again = TestServer::start();
    add(&again, "shelf", json!({}));
    for (written, wanted) in [
        ("{\n  \"active\": null\n}", None),
        (r#"{"active": ""}"#, None),
        (r#"{"active": "orbit"}"#, Some("orbit")),
        ("{ torn", Some("orbit")),
    ] {
        fs::write(again.app.paths.config_file("theme.json"), written).unwrap();
        assert_eq!(active(&again.app).as_deref(), wanted, "{written}");
    }
}

// spec 01 R57
#[test]
fn the_interface_has_the_same_sdk_number() {
    let interface = include_str!("../../../frontend/src/lib/themeSdk.ts");
    let number = interface.split_once("export const SDK_VERSION = ").unwrap().1;
    assert_eq!(number.lines().next().unwrap().trim(), SDK_VERSION.to_string());
}

#[test]
fn every_theme_we_ship_loads() {
    let themes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../themes");
    let shipped = manifest::list(&themes);
    assert!(shipped.iter().any(|theme| theme.id == "shelf"));
    for theme in shipped {
        assert!(theme.compatible && theme.warnings.is_empty(), "{}: {:?}", theme.id, theme.warnings);
        assert!(theme.styles.is_some(), "{}", theme.id);
    }
}

// spec 04 R12
#[tokio::test]
async fn the_active_profile_keeps_the_theme_it_put_on() {
    let server = TestServer::start();
    add(&server, "beach", json!({}));
    let id = profiles::active(&server.app).unwrap().id;
    let path = format!("/api/profiles/{id}");
    let named = server.ask(Method::PATCH, &path, &[], br#"{"name": "Maple"}"#.into()).await;
    assert_eq!(named.status, StatusCode::OK);
    for theme in [json!("beach"), Value::Null] {
        assert_eq!(put_on(&server, theme.clone()).await.0, StatusCode::OK);
        let profile = serde_json::to_value(profiles::active(&server.app).unwrap()).unwrap();
        assert_eq!(profile["theme"], theme);
    }
}
