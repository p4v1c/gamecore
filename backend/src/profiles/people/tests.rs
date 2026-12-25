use std::{fs, path::PathBuf};

use axum::http::Method;
use serde_json::{Value, json};

use super::*;
use crate::{
    foundation::{GameKey, RunId, SystemId},
    launch::{SessionRow, SessionState},
    server::testing::{TestAnswer, TestServer},
};

async fn send(server: &TestServer, method: Method, path: &str, body: Value) -> TestAnswer {
    server.ask(method, path, &[], body.to_string().into()).await
}

fn file(server: &TestServer) -> PathBuf {
    server.app.paths.profiles().join("profiles.json")
}

/// Maple is the first, Robin the second.
fn two(app: &App) -> (String, String) {
    let first = active(app).unwrap().id.to_string();
    update(app, &first, Edit { name: Some("Maple".into()), ..Edit::default() }).unwrap();
    (first, create(app, "Robin", None, None).unwrap().id.to_string())
}

fn playing(kind: SessionKind, state: SessionState) -> SessionView {
    let game = GameKey { game_key: "zelda.nes".into(), system_id: SystemId::parse("nes").unwrap() };
    let row = SessionRow { game, rom_path: String::new(), session: RunId(1), state, kind };
    match state {
        SessionState::Foreground => SessionView { front: Some(row), background: vec![] },
        SessionState::Background => SessionView { front: None, background: vec![row] },
    }
}

fn status(refused: &Error) -> u16 {
    match refused {
        Error::Refused { status, .. } => status.as_u16(),
        Error::Failed(_) => 500,
    }
}

// spec 04 R1
#[tokio::test]
async fn the_first_read_makes_one_unnamed_profile_and_keeps_it() {
    let server = TestServer::start();
    let made = server.get("/api/profiles").await.json();
    assert_eq!(made["profiles"].as_array().unwrap().len(), 1);
    assert_eq!((&made["profiles"][0]["name"], &made["profiles"][0]["primary"]), (&json!(""), &json!(true)));
    assert_eq!(made["profiles"][0]["id"], made["active"]);
    assert_eq!(made["active"].as_str().unwrap().len(), 16);
    let again = server.get("/api/profiles/active").await.json();
    assert_eq!(again, made["profiles"][0]);
    let kept: Value = serde_json::from_slice(&fs::read(file(&server)).unwrap()).unwrap();
    assert_eq!(kept["profiles"][0], again);
}

// spec 04 R2, R3, R10
// spec 04 R1; each of them saw no folder, and the slower ones failed to make it
#[test]
fn the_first_reads_of_a_new_box_may_come_at_once() {
    for _ in 0..20 {
        let server = TestServer::start();
        // The server makes it at its start; whoever deletes it is served all the same.
        fs::remove_dir(server.app.paths.profiles()).unwrap();
        let gate = std::sync::Barrier::new(8);
        let read = || {
            gate.wait();
            active(&server.app).map(|profile| profile.id.to_string()).map_err(|error| format!("{error:?}"))
        };
        let answers: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(read)).collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        let first = answers[0].clone().unwrap();
        assert!(answers.iter().all(|answer| answer.as_ref() == Ok(&first)), "{answers:?}");
    }
}

#[tokio::test]
async fn a_rename_keeps_the_id_and_an_absent_key_changes_nothing() {
    let server = TestServer::start();
    let refused = server.post("/api/profiles", json!({"name": "Robin"})).await;
    assert_eq!(refused.status.as_u16(), 409);
    assert_eq!(refused.json()["detail"], "Name the first profile before adding another.");

    let id = active(&server.app).unwrap().id;
    let path = format!("/api/profiles/{id}");
    let named = send(&server, Method::PATCH, &path, json!({"name": " Maple ", "avatar": "owl"})).await.json();
    assert_eq!(
        (&named["name"], &named["avatar"], &named["id"]),
        (&json!("Maple"), &json!("owl"), &json!(id))
    );
    let kept = send(&server, Method::PATCH, &path, json!({"name": null, "color": "#127a6d"})).await.json();
    assert_eq!((&kept["name"], &kept["avatar"]), (&json!("Maple"), &json!("owl")));
    let cleared = send(&server, Method::PATCH, &path, json!({"avatar": null})).await.json();
    assert_eq!((&cleared["avatar"], &cleared["color"]), (&Value::Null, &json!("#127a6d")));

    for (body, status) in [
        (json!({"avatar": "rocket"}), 400),
        (json!({"color": "#000000"}), 400),
        (json!({"theme": "nowhere"}), 400),
        (json!({"theme": "../../config"}), 400),
        (json!({"name": "x".repeat(201)}), 422),
        (json!({"name": 3}), 422),
    ] {
        assert_eq!(send(&server, Method::PATCH, &path, body.clone()).await.status.as_u16(), status, "{body}");
    }
    assert_eq!(serde_json::to_value(active(&server.app).unwrap()).unwrap(), cleared, "nothing is half kept");
}

// spec 04 R4
#[test]
fn the_last_and_the_first_profile_stay_and_the_first_takes_over() {
    let server = TestServer::start();
    let app = &server.app;
    let alone = active(app).unwrap().id;
    let refused = delete(app, alone.as_str(), SessionView::default()).unwrap_err();
    assert_eq!(refused.words(), "The last profile cannot be deleted.");
    let (maple, robin) = two(app);
    let refused = delete(app, &maple, SessionView::default()).unwrap_err();
    assert_eq!(refused.words(), "Maple keeps the saves made before profiles and cannot be deleted.");
    switch(app, &robin, SessionView::default()).unwrap();
    assert_eq!(delete(app, &robin, SessionView::default()).unwrap(), maple);
    assert_eq!(active(app).unwrap().id.as_str(), maple);
    assert_eq!(status(&delete(app, &robin, SessionView::default()).unwrap_err()), 404);
}

// spec 04 R5
#[test]
fn nobody_takes_the_place_of_who_plays() {
    let server = TestServer::start();
    let app = &server.app;
    let (maple, robin) = two(app);
    switch(app, &robin, playing(SessionKind::App, SessionState::Foreground)).unwrap();
    for state in [SessionState::Foreground, SessionState::Background] {
        let session = || playing(SessionKind::Game, state);
        for refused in
            [switch(app, &maple, session()).unwrap_err(), delete(app, &robin, session()).unwrap_err()]
        {
            assert_eq!(status(&refused), 409);
            assert_eq!(refused.words(), "Close zelda.nes before switching profile.");
        }
        switch(app, &robin, session()).unwrap();
    }
    assert_eq!(active(app).unwrap().id.as_str(), robin);
}

// spec 04 R6, R7
#[test]
fn a_broken_file_is_put_aside_and_not_lost() {
    for broken in
        ["{ not json", "[]", r#"{"active": "x", "profiles": []}"#, r#"{"profiles": [{"name": "x"}]}"#]
    {
        let server = TestServer::start();
        fs::create_dir_all(server.app.paths.profiles()).unwrap();
        fs::write(file(&server), broken).unwrap();
        assert_eq!(active(&server.app).unwrap().name, "");
        let names = fs::read_dir(server.app.paths.profiles()).unwrap();
        let aside = names.map(|entry| entry.unwrap().path());
        let mut aside = aside.filter(|path| path.to_string_lossy().contains(".broken-"));
        assert_eq!(fs::read_to_string(aside.next().unwrap()).unwrap(), broken);
    }
}

// spec 04 R8
#[test]
fn a_file_that_cannot_be_opened_is_not_a_broken_one() {
    let server = TestServer::start();
    // What a program that holds the file does, on every system: it is there and does not open.
    fs::create_dir_all(file(&server)).unwrap();
    assert!(active(&server.app).is_err());
    assert!(set_auto_login(&server.app, true).is_err());
    assert_eq!(fs::read_dir(server.app.paths.profiles()).unwrap().count(), 1, "nothing was put aside");
}

#[test]
fn a_file_of_the_present_edition_is_read_and_keeps_what_is_not_known() {
    let server = TestServer::start();
    fs::create_dir_all(server.app.paths.profiles()).unwrap();
    let written = json!({"active": "0f3a", "auto_login": true, "profiles": [
        {"id": "0f3a", "name": "Maple", "color": "#b8501b", "avatar": "fox", "primary": true,
         "created": "2026-12-24T01:02:03+00:00", "theme": null,
         "controllers": [{"id": "054c:0ce6", "name": "DualSense"}], "ownersNote": "kept"}], "later": 1});
    fs::write(file(&server), written.to_string()).unwrap();
    set_auto_login(&server.app, true).unwrap();
    let kept: Value = serde_json::from_slice(&fs::read(file(&server)).unwrap()).unwrap();
    assert_eq!(kept, written);
}

// spec 04 R12
#[test]
fn a_theme_that_is_gone_does_not_stop_a_switch() {
    let server = TestServer::start();
    let app = &server.app;
    remember_theme(app, Some("neon")).unwrap();
    assert_eq!(active(app).unwrap().theme, None, "nobody made profiles");
    let (maple, robin) = two(app);
    remember_theme(app, Some("neon")).unwrap();
    assert_eq!(active(app).unwrap().theme, Some(Some("neon".into())));
    switch(app, &robin, SessionView::default()).unwrap();
    assert_eq!(switch(app, &maple, SessionView::default()).unwrap().theme, Some(Some("neon".into())));
}

// spec 04 R13
#[tokio::test]
async fn a_pad_is_shown_on_one_profile_only() {
    let server = TestServer::start();
    let app = &server.app;
    let (maple, robin) = two(app);
    let path = format!("/api/profiles/{maple}/controllers");
    let refused = server.post(&path, json!({"id": "aa:bb:cc:dd:ee:ff"})).await;
    assert_eq!(refused.status.as_u16(), 404);
    assert_eq!(refused.json()["detail"], "That controller is not connected. Turn it on, then try again.");

    let pad = ProfilePad { id: "aa:bb:cc:dd:ee:ff".into(), name: "DualSense".into() };
    show_pad(app, &maple, &pad).unwrap();
    show_pad(app, &robin, &pad).unwrap();
    let shown = show_pad(app, &robin, &pad).unwrap();
    assert_eq!(shown.controllers, Some(vec![pad]), "twice is once");
    let path = |id: &str| format!("/api/profiles/{id}/controllers/aa%3Abb%3Acc%3Add%3Aee%3Aff");
    let gone = send(&server, Method::DELETE, &path(&maple), Value::Null).await;
    assert_eq!(gone.json()["detail"], "That controller is not on this profile.");
    let left = send(&server, Method::DELETE, &path(&robin), Value::Null).await.json();
    assert_eq!(left["controllers"], json!([]));

    assert!(!shown_key("aa:bb:cc:dd:ee:ff").contains("cc:dd"));
    assert_eq!(shown_key("054c:0ce6"), "054c:0ce6");
}
