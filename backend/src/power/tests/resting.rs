//! Rest mode: the sleep somebody chose.

use axum::http::StatusCode;

use super::*;
use crate::power::{on_input, standby::tick};

const SUSPEND: &str = "sleep: suspend";
const PADS_OFF: &str = "sleep: disconnect 0 pads";
const REFUSED: &str = "This PC can’t sleep right now. Turn it off instead.";

fn position(calls: &[String], call: &str) -> usize {
    calls.iter().position(|known| known == call).unwrap_or_else(|| panic!("no {call} in {calls:?}"))
}

// spec 08 R28, R44, R46
#[tokio::test(flavor = "multi_thread")]
async fn a_rest_on_linux_is_announced_by_the_system_and_released_when_all_is_done() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    let answer = console.server.post("/api/power/rest", json!(null)).await;
    assert_eq!((answer.status, answer.json()), (StatusCode::OK, json!({"ok": true, "forced": 0})));
    console.wait_for_event("power:sleeping").await;
    console.wait_for_call("sleep: released", 1).await;
    let calls = console.calls();
    assert!(position(&calls, SUSPEND) < position(&calls, PADS_OFF));
    assert!(position(&calls, PADS_OFF) < position(&calls, "sleep: released"));
    assert_eq!(console.state().await, json!({"resting": true, "resumes": 0, "sleeping": true}));

    console.happen("wake", json!(null));
    assert_eq!(console.wait_for_event("power:resumed").await, json!({"resumes": 1}));
    assert_eq!(console.state().await, json!({"resting": false, "resumes": 1, "sleeping": false}));
    assert_eq!(console.count(PADS_OFF), 1);
}

// spec 08 R30
#[tokio::test(flavor = "multi_thread")]
async fn a_rest_closes_the_games_and_nothing_starts_until_the_wake() {
    let mut console = Console::listening(Os::Linux, "suspend").await;
    assert_eq!(console.open().await.status, StatusCode::OK);
    let answer = console.server.post("/api/power/rest", json!(null)).await;
    assert_eq!(answer.json(), json!({"ok": true, "forced": 0}));
    assert_eq!(console.server.get("/api/games/session").await.json(), json!({}));
    let calls = console.calls();
    let closed = calls.iter().rposition(|call| call.starts_with("tree: ")).unwrap();
    assert!(closed < position(&calls, SUSPEND));
    let refused = console.open().await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.json()["detail"], "The box is going to sleep.");
    console.wait_for_call("sleep: released", 1).await;
    console.happen("wake", json!(null));
    console.wait_for_event("power:resumed").await;
    assert_eq!(console.open().await.status, StatusCode::OK);
}

// spec 08 R35
#[tokio::test(flavor = "multi_thread")]
async fn on_windows_everything_is_done_before_the_sleep_is_asked_and_a_refusal_takes_it_back() {
    let mut console = Console::listening(Os::Windows, "refused").await;
    let answer = console.server.post("/api/power/rest", json!(null)).await;
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer.json()["detail"], REFUSED);
    let calls = console.calls();
    assert!(position(&calls, PADS_OFF) < position(&calls, SUSPEND));
    assert_eq!(console.events_so_far(), ["power:sleeping"]);
    assert_eq!(console.state().await, json!({"resting": false, "resumes": 0, "sleeping": false}));
}

// spec 08 R31
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_sleep_says_why_and_the_next_one_may_be_asked() {
    let console = Console::on(Os::Linux);
    for _ in 0..2 {
        let answer = console.server.post("/api/power/rest", json!(null)).await;
        assert_eq!(answer.json()["detail"], "Couldn’t sleep. Update GameCore, then try again.");
    }
}

// spec 08 R31
#[tokio::test(flavor = "multi_thread")]
async fn a_second_press_is_refused_and_a_wake_nobody_said_is_found() {
    let mut console = Console::on(Os::Linux);
    console.happen("sleep-kind", json!({"kind": "suspend"}));
    assert_eq!(console.server.post("/api/power/rest", json!(null)).await.status, StatusCode::OK);
    let again = console.server.post("/api/power/rest", json!(null)).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.json()["detail"], "The box is already going to sleep.");
    console.wait_for_event("power:resumed").await;
    assert_eq!(console.state().await["resting"], false);
}

// spec 08 R41
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_without_any_sleep_refuses_before_it_closes_a_game() {
    let mut console = Console::on(Os::Windows);
    console.happen("sleep-kind", json!({"kind": "none"}));
    let answer = console.server.post("/api/power/rest", json!(null)).await;
    assert_eq!(answer.json()["detail"], REFUSED);
    assert!(console.calls().is_empty());
    assert!(console.events_so_far().is_empty());
}

// spec 08 R40
#[tokio::test(flavor = "multi_thread")]
async fn a_hand_on_the_touchpad_delays_the_sleep_and_does_not_prevent_it() {
    let console = Console::on(Os::Windows);
    console.happen("sleep-kind", json!({"kind": "suspend"}));
    console.happen("input-idle", json!({"ms": 0}));
    let start = Instant::now();
    assert_eq!(console.server.post("/api/power/rest", json!(null)).await.status, StatusCode::OK);
    assert!(start.elapsed() >= Duration::from_millis(400));
    assert_eq!(console.count(SUSPEND), 1);
}

// spec 08 R37, R38
#[tokio::test(flavor = "multi_thread")]
async fn a_modern_standby_screen_that_comes_back_at_once_is_put_out_again() {
    let mut console = Console::listening(Os::Windows, "modern-standby").await;
    assert_eq!(console.server.post("/api/power/rest", json!(null)).await.status, StatusCode::OK);
    for times in 2..=4 {
        console.happen("screen-on", json!(null));
        console.wait_for_call(SUSPEND, times).await;
    }
    // Past the time after which another PC opens its launches again.
    tokio::time::sleep(Duration::from_millis(2300)).await;
    assert_eq!(console.state().await["resting"], true);
    assert!(!console.events_so_far().contains(&"power:resumed".to_owned()));
    console.happen("screen-on", json!(null));
    console.wait_for_event("power:resumed").await;
}

// spec 08 R36, R39
#[tokio::test(flavor = "multi_thread")]
async fn a_press_during_a_rest_tells_the_pc_nothing_and_a_later_one_wakes() {
    let mut console = Console::listening(Os::Windows, "modern-standby").await;
    console.server.post("/api/power/rest", json!(null)).await;
    on_input(console.app());
    tick(console.app()).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!((console.count("screen: activity"), console.count("screen: on")), (0, 0));

    let ago = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
    {
        let mut rest = lock(&console.app().power.rest);
        rest.announce(ago);
        rest.darkened(ago);
    }
    on_input(console.app());
    console.wait_for_event("power:resumed").await;
    assert_eq!(console.count("screen: on"), 1);
    assert_eq!(console.count("screen: activity"), 0);
}
