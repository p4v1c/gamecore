//! The idle timers and the power plan: the owner's values are on the disk before they are changed.

use super::*;
use crate::power::{light_screen, settle};

const TIMERS: &str = "display-timeout-handoff.json";
const PLAN: &str = "power-plan-handoff.json";

fn of_windows() -> Value {
    json!({"windows_timeouts": {"display_ac": 900, "display_dc": 300, "sleep_ac": 1800, "sleep_dc": 900}})
}

fn never_on_windows() -> String {
    r#"screen: idle timers {"windows_timeouts":{"display_ac":0,"display_dc":0,"sleep_ac":0,"sleep_dc":0}}"#
        .to_owned()
}

fn given_back() -> String {
    format!("screen: idle timers {}", of_windows())
}

// spec 08 R19
#[tokio::test(flavor = "multi_thread")]
async fn a_second_claim_keeps_the_values_of_the_owner() {
    let console = Console::on(Os::Windows);
    settle(console.app()).await.unwrap();
    assert_eq!(console.file(TIMERS), Some(of_windows()));
    // A plan that something else has changed since.
    let other =
        json!({"windows_timeouts": {"display_ac": 60, "display_dc": 0, "sleep_ac": 0, "sleep_dc": 0}});
    console.happen("idle-timers", json!({"timers": other}));
    settle(console.app()).await.unwrap();
    assert_eq!(console.file(TIMERS), Some(of_windows()));
    assert_eq!(console.count(&never_on_windows()), 2);
}

// spec 08 R19, R21
#[tokio::test(flavor = "multi_thread")]
async fn claim_release_claim_still_knows_the_values_and_a_release_leaves_nothing() {
    let console = Console::on(Os::Windows);
    let switch = |enabled: bool| console.server.post("/api/standby/config", json!({"enabled": enabled}));
    settle(console.app()).await.unwrap();
    switch(false).await;
    assert_eq!(console.count(&given_back()), 1);
    assert_eq!(console.file(TIMERS), None);
    switch(false).await;
    assert_eq!(console.count(&given_back()), 1, "nothing left to give back");
    switch(true).await;
    assert_eq!(console.file(TIMERS), Some(of_windows()));
}

// spec 08 R20
#[tokio::test(flavor = "multi_thread")]
async fn a_claim_that_changed_nothing_leaves_no_note_and_a_failed_release_keeps_it() {
    let console = Console::on(Os::Windows);
    console.happen("idle-timers", json!({"locked": true}));
    assert!(settle(console.app()).await.is_err());
    assert_eq!(console.file(TIMERS), None);

    console.happen("idle-timers", json!({"locked": false}));
    settle(console.app()).await.unwrap();
    console.happen("idle-timers", json!({"locked": true}));
    console.server.post("/api/standby/config", json!({"enabled": false})).await;
    assert_eq!(console.file(TIMERS), Some(of_windows()));
}

/// It may hold the only copy of the owner's values: unreadable is not empty.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_note_that_cannot_be_read_is_neither_deleted_nor_written_over() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let console = Console::on(Os::Windows);
    let allow = |name: &str, mode| {
        fs::set_permissions(console.app().paths.config_file(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    let (note, screen) = (console.app().power.plan_note.clone(), console.app().machine.screen.clone());
    settle(console.app()).await.unwrap();
    crate::power::saving::save(&*screen, &lock(&note)).unwrap();
    allow(TIMERS, 0o000);
    allow(PLAN, 0o000);
    if fs::read(console.app().paths.config_file(PLAN)).is_ok() {
        return; // Root reads everything.
    }
    let before = console.calls();

    let other =
        json!({"windows_timeouts": {"display_ac": 60, "display_dc": 0, "sleep_ac": 0, "sleep_dc": 0}});
    console.happen("idle-timers", json!({"timers": other}));
    assert!(settle(console.app()).await.is_err());
    set_file(console.app(), "standby.json", &json!({"enabled": false}));
    assert!(settle(console.app()).await.is_err());
    assert!(crate::power::saving::save(&*screen, &lock(&note)).is_err());
    assert!(crate::power::saving::restore(&*screen, &lock(&note), true).is_err());
    assert_eq!(console.calls(), before, "nothing is changed that is not known");

    allow(TIMERS, 0o600);
    allow(PLAN, 0o600);
    assert_eq!(console.file(TIMERS), Some(of_windows()));
    assert_eq!(console.file(PLAN), Some(json!({"plan": "balanced"})));
}

/// A note that cannot be written: the values of the owner would be lost for good.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_changed_that_could_not_be_noted() {
    let console = Console::on(Os::Windows);
    std::fs::create_dir(console.app().paths.config_file(TIMERS)).unwrap();
    assert!(settle(console.app()).await.is_err());
    assert_eq!(console.count(&never_on_windows()), 0);
}

// spec 08 R27
#[tokio::test(flavor = "multi_thread")]
async fn a_note_of_the_other_system_is_dropped_without_writing() {
    let console = Console::on(Os::Windows);
    set_file(console.app(), TIMERS, &json!({"previous": "900", "x_previous": {"dpms": [0, 0, 900]}}));
    set_file(console.app(), "standby.json", &json!({"enabled": false}));
    settle(console.app()).await.unwrap();
    assert_eq!(console.file(TIMERS), None);
    assert!(!console.calls().iter().any(|call| call.contains("idle timers")));
}

/// The note as the present Linux edition writes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_of_the_present_edition_is_given_back() {
    let console = Console::on(Os::Linux);
    console.happen("idle-timers", json!({"timers": {"previous": "-1"}}));
    set_file(console.app(), TIMERS, &json!({"previous": "600", "x_previous": {"saver": [600, 600]}}));
    settle(console.app()).await.unwrap();
    assert!(console.file(TIMERS).is_some(), "already ours");
    console.server.post("/api/standby/config", json!({"enabled": false})).await;
    assert_eq!(console.count(r#"screen: idle timers {"previous":"600"}"#), 1);
    assert_eq!(console.file(TIMERS), None);
}

// spec 08 R25
#[tokio::test(flavor = "multi_thread")]
async fn without_standby_the_x_timers_are_held_and_the_others_left() {
    let console = Console::on(Os::Linux);
    console.happen("idle-timers", json!({"timers": {"previous": "900"}}));
    set_file(console.app(), "standby.json", &json!({"enabled": false}));
    settle(console.app()).await.unwrap();
    assert_eq!(console.calls(), ["screen: hold X timers"]);
    let console = Console::on(Os::Windows);
    set_file(console.app(), "standby.json", &json!({"enabled": false}));
    settle(console.app()).await.unwrap();
    assert!(console.calls().is_empty());
}

// spec 08 R26, R14
#[tokio::test(flavor = "multi_thread")]
async fn an_application_takes_nothing_and_gives_a_former_claim_back() {
    let folder = tempfile::tempdir().unwrap();
    let app = application(Os::Windows, &folder);
    set_file(&app, "standby.json", &json!({"enabled": true}));
    settle(&app).await.unwrap();
    assert!(app.machine.fake.as_ref().unwrap().calls().is_empty());
    set_file(&app, TIMERS, &of_windows());
    settle(&app).await.unwrap();
    assert_eq!(app.machine.fake.as_ref().unwrap().calls(), [given_back()]);
    assert_eq!(file(&app, TIMERS), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_stops_gives_the_timers_back() {
    let console = Console::on(Os::Windows);
    settle(console.app()).await.unwrap();
    console.app().stopping.cancel();
    crate::power::give_back(console.app()).await;
    assert_eq!(console.file(TIMERS), None);
    // The watcher may be in the middle of its tick.
    settle(console.app()).await.unwrap();
    assert_eq!(console.file(TIMERS), None);
}

// spec 08 R3
#[tokio::test(flavor = "multi_thread")]
async fn a_server_started_again_finds_the_plan_to_restore() {
    let console = Console::on(Os::Windows);
    set_file(console.app(), PLAN, &json!({"plan": "gaming"}));
    light_screen(console.app()).await.unwrap();
    assert_eq!(console.calls(), ["screen: on", "screen: power plan gaming"]);
    assert_eq!(console.file(PLAN), None);
    light_screen(console.app()).await.unwrap();
    assert_eq!(console.count("screen: power plan gaming"), 1, "no sleep before, no plan changed");
}

// spec 08 R15
#[tokio::test(flavor = "multi_thread")]
async fn a_noted_plan_is_never_written_over_and_a_refused_change_leaves_no_note() {
    let console = Console::on(Os::Windows);
    let note = console.app().power.plan_note.clone();
    let screen = console.app().machine.screen.clone();
    let save = || crate::power::saving::save(&*screen, &lock(&note));
    save().unwrap();
    assert_eq!(console.file(PLAN), Some(json!({"plan": "balanced"})));
    save().unwrap();
    assert_eq!(console.file(PLAN), Some(json!({"plan": "balanced"})));

    let console = Console::on(Os::Windows);
    console.happen("power-plan", json!({"locked": true}));
    let note = console.app().power.plan_note.clone();
    assert!(crate::power::saving::save(&*console.app().machine.screen, &lock(&note)).is_err());
    assert_eq!(console.file(PLAN), None);
}
