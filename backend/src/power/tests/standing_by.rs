//! Standby: what the player sees when nobody touches the console.

use super::*;
use crate::power::{light_screen, on_input, standby::tick, wake};

const OFF: &str = "screen: off";
const ON: &str = "screen: on";

async fn asleep(system: Os) -> Console {
    let mut console = Console::on(system);
    console.leave_alone(30);
    let (app, _) = (console.app().clone(), console.events_so_far());
    let dark = tokio::spawn(async move { tick(&app).await });
    console.wait_for_event("standby:sleep").await;
    console.server.post("/api/standby/dark", json!(null)).await;
    dark.await.unwrap();
    assert_eq!(console.stage(), Stage::Sleep);
    console
}

// spec 08 R11
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_goes_off_once_the_interface_is_black() {
    let mut console = Console::on(Os::Linux);
    console.leave_alone(30);
    // Of the time before: it counts for nothing.
    console.server.post("/api/standby/dark", json!(null)).await;
    let app = console.app().clone();
    let start = Instant::now();
    let dark = tokio::spawn(async move { tick(&app).await });
    console.wait_for_event("standby:sleep").await;
    assert_eq!(console.count(OFF), 0);
    console.server.post("/api/standby/dark", json!(null)).await;
    dark.await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(console.calls(), ["screen: hold X timers", OFF, "screen: power plan saving"]);
}

// spec 08 R11
#[tokio::test(flavor = "multi_thread")]
async fn an_interface_that_never_answers_does_not_keep_the_screen_on() {
    let mut console = Console::on(Os::Linux);
    console.leave_alone(30);
    let start = Instant::now();
    tick(console.app()).await;
    assert!(start.elapsed() > Duration::from_millis(900), "it had the time to fade");
    assert_eq!(console.count(OFF), 1);
    assert_eq!(console.events_so_far(), ["standby:sleep"]);

    // Nobody to wait for.
    let server = TestServer::start();
    let ago = Instant::now().checked_sub(Duration::from_secs(1800)).unwrap();
    lock(&server.app.power.stages).touch(ago);
    tick(&server.app).await;
    assert!(server.pc().calls().iter().any(|call| call == OFF));
}

// spec 08 R11
#[tokio::test(flavor = "multi_thread")]
async fn a_press_during_the_fade_keeps_the_screen_on() {
    let mut console = Console::on(Os::Linux);
    console.leave_alone(30);
    let app = console.app().clone();
    let dark = tokio::spawn(async move { tick(&app).await });
    console.wait_for_event("standby:sleep").await;
    on_input(console.app());
    console.wait_for_event("standby:exit").await;
    dark.await.unwrap();
    assert_eq!(console.count(OFF), 0);
    assert_eq!(console.stage(), Stage::Active);
}

// spec 08 R1, R16
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_lights_the_screen_whatever_the_state_says() {
    let mut console = Console::on(Os::Linux);
    console.server.post("/api/standby/exit", json!(null)).await;
    assert_eq!(console.calls(), [ON, "screen: power plan full"]);
    assert_eq!(console.events_so_far(), ["standby:exit"]);
    let console = asleep(Os::Linux).await;
    wake(console.app()).await;
    assert_eq!(console.stage(), Stage::Active);
    assert_eq!(console.count(ON), 1);
}

// spec 08 R2
#[tokio::test(flavor = "multi_thread")]
async fn a_server_started_again_lights_the_screen_without_a_word() {
    let mut console = Console::on(Os::Linux);
    light_screen(console.app()).await.unwrap();
    assert_eq!(console.count(ON), 1);
    assert!(console.events_so_far().is_empty());
}

// spec 08 R5
#[tokio::test(flavor = "multi_thread")]
async fn only_switching_standby_off_wakes_a_sleeping_console() {
    let console = asleep(Os::Linux).await;
    let set = |body| console.server.post("/api/standby/config", body);
    set(json!({"screensaver_mins": 5})).await;
    set(json!({"enabled": true})).await;
    assert_eq!((console.stage(), console.count(ON)), (Stage::Sleep, 0));
    assert_eq!(set(json!({"enabled": false})).await.json()["enabled"], false);
    assert_eq!((console.stage(), console.count(ON)), (Stage::Active, 1));
}

// spec 08 R12
#[tokio::test(flavor = "multi_thread")]
async fn a_press_is_told_to_the_pc_and_a_refusal_changes_nothing() {
    let console = Console::on(Os::Linux);
    console.server.pc().refuse("screen", true);
    for _ in 0..50 {
        on_input(console.app());
    }
    // The first after a silence lights the screen as well.
    console.wait_for_call(ON, 1).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!((console.count("screen: activity"), console.count(ON)), (1, 1));
}

// spec 08 R14
#[tokio::test(flavor = "multi_thread")]
async fn an_application_leaves_the_plan_alone() {
    let folder = tempfile::tempdir().unwrap();
    let app = application(Os::Linux, &folder);
    assert!(!standby::settings(&app).await.unwrap().enabled);
    set_file(&app, "standby.json", &json!({"enabled": true}));
    let ago = Instant::now().checked_sub(Duration::from_secs(1800)).unwrap();
    lock(&app.power.stages).touch(ago);
    tick(&app).await;
    wake(&app).await;
    assert_eq!(app.machine.fake.as_ref().unwrap().calls(), [OFF, ON]);
}

// spec 08 R18
#[tokio::test(flavor = "multi_thread")]
async fn on_the_desktop_of_windows_nothing_is_taken_or_darkened() {
    let console = Console::on(Os::Windows);
    crate::power::settle(console.app()).await.unwrap();
    console.server.post("/api/standby/desktop", json!({"active": true})).await;
    assert_eq!(console.file("display-timeout-handoff.json"), None);
    console.leave_alone(300);
    tick(console.app()).await;
    assert_eq!((console.stage(), console.count(OFF)), (Stage::Active, 0));
    assert_eq!(console.file("display-timeout-handoff.json"), None);
    console.server.post("/api/standby/desktop", json!({"active": false})).await;
    assert!(console.file("display-timeout-handoff.json").is_some());
    tick(console.app()).await;
    assert_eq!(console.stage(), Stage::Active);
}
