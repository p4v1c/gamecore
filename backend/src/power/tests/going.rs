//! The sleeps nobody asked GameCore for, the wakes, and the ways out.

use axum::http::StatusCode;

use super::*;
use crate::power::{wake_number, wake_rights};

// spec 08 R42, R43
#[tokio::test(flavor = "multi_thread")]
async fn the_power_button_closes_everything_and_the_system_waits_for_it() {
    let mut console = Console::listening(Os::Windows, "suspend").await;
    console.happen("sleep", json!(null));
    console.wait_for_event("power:sleeping").await;
    console.wait_for_call("sleep: released", 1).await;
    let calls = console.calls();
    let place = |call: &str| calls.iter().position(|known| known == call).unwrap();
    assert!(place("sleep: disconnect 0 pads") < place("sleep: released"));
    assert_eq!(console.state().await["sleeping"], true);
    console.happen("wake", json!(null));
    console.wait_for_event("standby:exit").await;
    console.wait_for_event("power:resumed").await;
    assert_eq!(wake_number(console.app()), 1);
    assert!(!lock(&console.app().power.rest).was_swept);
}

// spec 08 R46, R47, R59
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_that_refuses_everything_still_sleeps_and_wakes() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    for concern in ["sleep", "screen", "windows"] {
        console.server.pc().refuse(concern, true);
    }
    console.happen("sleep", json!(null));
    console.wait_for_call("sleep: released", 1).await;
    console.happen("wake", json!(null));
    console.wait_for_event("power:resumed").await;
    assert_eq!(console.state().await, json!({"resting": false, "resumes": 1, "sleeping": false}));
}

// spec 08 R48
#[tokio::test(flavor = "multi_thread")]
async fn the_wake_is_announced_only_after_the_tv_had_the_time_for_a_picture() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    set_file(console.app(), "standby.json", &json!({"wake_settle_secs": 0.6}));
    console.happen("sleep", json!(null));
    console.wait_for_call("sleep: released", 1).await;
    console.happen("wake", json!(null));
    console.wait_for_event("standby:exit").await;
    let lit = Instant::now();
    assert_eq!(console.state().await, json!({"resting": false, "resumes": 0, "sleeping": true}));
    console.wait_for_event("power:resumed").await;
    assert!(lit.elapsed() >= Duration::from_millis(500));
}

/// A TV that was off comes back in the mode it likes, not in the one the player confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn the_wake_puts_the_confirmed_mode_back_before_the_interface_shows() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    set_file(console.app(), "display.json", &json!({"width": 3840, "height": 2160, "rate": 60.0}));
    console.happen("sleep", json!(null));
    console.wait_for_call("sleep: released", 1).await;
    console.happen("wake", json!(null));
    console.wait_for_event("power:resumed").await;
    assert_eq!(console.count("display_modes: HDMI-1 3840x2160@60"), 1);
}

/// The present server stopped here, with the TV black.
#[tokio::test(flavor = "multi_thread")]
async fn a_delay_written_by_hand_does_not_stop_the_wake() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    set_file(console.app(), "standby.json", &json!({"wake_settle_secs": -3, "sleep_mins": "late"}));
    console.happen("sleep", json!(null));
    console.happen("wake", json!(null));
    console.wait_for_event("power:resumed").await;
}

// spec 08 R43
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_without_a_sleep_does_nothing() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    console.happen("wake", json!(null));
    tokio::time::sleep(QUIET).await;
    assert!(console.events_so_far().is_empty());
    assert!(console.calls().is_empty());
}

// spec 08 R51
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_that_says_nothing_of_its_sleeps_costs_a_warning() {
    let console = Console::on(Os::Linux);
    console.server.pc().refuse("sleep", true);
    let listening = crate::power::sleep::follow(console.app().clone());
    tokio::time::timeout(PATIENCE, listening).await.unwrap();
}

// spec 08 R52
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_stops_holds_no_sleep_back() {
    let mut console = Console::on(Os::Linux);
    let listening = tokio::spawn(crate::power::sleep::follow(console.app().clone()));
    tokio::time::sleep(QUIET).await;
    listening.abort();
    assert!(listening.await.unwrap_err().is_cancelled());
    console.happen("sleep", json!(null));
    console.wait_for_call("sleep: released", 1).await;
    assert!(console.events_so_far().is_empty());
}

// spec 08 R60
#[tokio::test(flavor = "multi_thread")]
async fn a_console_says_what_may_wake_it_and_an_application_does_not() {
    let console = Console::on(Os::Linux);
    wake_rights::look(console.app()).await;
    wake_rights::look(console.app()).await;
    assert_eq!(console.calls(), ["sleep: allow 0 pads to wake"]);
    let folder = tempfile::tempdir().unwrap();
    let app = application(Os::Linux, &folder);
    wake_rights::watch(app.clone()).await;
    assert!(app.machine.fake.as_ref().unwrap().calls().is_empty());
}

// spec 08 R34
#[tokio::test(flavor = "multi_thread")]
async fn both_names_of_the_closing_route_give_both_answers_and_no_sleep() {
    let console = Console::on(Os::Linux);
    for path in ["/api/power/close", "/api/power/close-games"] {
        for body in [json!(null), json!({}), json!({"leaving": true})] {
            let answer = console.server.post(path, body).await;
            assert_eq!(answer.json(), json!({"forced": 0, "survivors": []}));
        }
    }
    assert!(console.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pc_is_switched_off_by_force_only_when_it_is_a_console() {
    let console = Console::on(Os::Windows);
    assert_eq!(console.server.post("/api/power/shutdown", json!({})).await.json(), json!({"ok": true}));
    assert_eq!(console.server.post("/api/power/reboot", json!({})).await.json(), json!({"ok": true}));
    assert_eq!(console.calls(), ["power: shut down, force true", "power: restart, force true"]);
    let folder = tempfile::tempdir().unwrap();
    let app = application(Os::Windows, &folder);
    crate::power::rest::turn_off(&app, false).await.unwrap();
    assert_eq!(app.machine.fake.as_ref().unwrap().calls(), ["power: shut down, force false"]);
    console.server.pc().refuse("power", true);
    let refused = console.server.post("/api/power/reboot", json!({})).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.json()["detail"], "This PC can’t restart right now. Try again.");
}
