use std::{
    fs,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

use axum::http::StatusCode;
use platform::{DisplayModes, Os};
use serde_json::{Value, json};

use super::*;
use crate::{
    foundation::{GameKey, RunId, SystemId, config::Config},
    launch::{SessionKind, SessionRow, SessionState},
    server::testing::TestServer,
};

const SHORT: Duration = Duration::from_millis(50);

fn wanted(width: u32, height: u32) -> Confirmed {
    Confirmed { width, height, rate: 60.0, output: String::new() }
}

async fn width_now(server: &TestServer) -> Value {
    server.get("/api/settings/display").await.json()["current"]["width"].clone()
}

async fn ask(server: &TestServer, width: u32, height: u32) -> (StatusCode, Value) {
    let body = json!({"width": width, "height": height, "rate": 60});
    let answer = server.post("/api/settings/display/mode", body).await;
    (answer.status, answer.json())
}

// spec 08 R62
#[tokio::test]
async fn a_mode_the_screen_never_offered_is_refused() {
    let server = TestServer::start();
    let (status, body) = ask(&server, 1000, 1000).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["detail"], "This screen does not offer that mode.");
    assert!(server.pc().calls().is_empty());
}

// spec 08 R62
#[test]
fn a_game_that_runs_or_waits_refuses_a_change() {
    let row = SessionRow {
        game: GameKey { game_key: "a.nes".into(), system_id: SystemId::parse("nes").unwrap() },
        rom_path: String::new(),
        session: RunId(1),
        state: SessionState::Background,
        kind: SessionKind::Game,
    };
    assert!(refuse_under_a_game(&SessionView::default()).is_ok());
    let suspended = SessionView { front: None, background: vec![row.clone()] };
    let running = SessionView { front: Some(row), background: vec![] };
    for session in [suspended, running] {
        assert!(matches!(refuse_under_a_game(&session), Err(Error::Refused { status, .. }) if status == 409));
    }
}

// spec 08 R63
#[tokio::test]
async fn the_mode_before_comes_back_when_nobody_confirms() {
    let server = TestServer::start();
    assert!(change_for(&server.app, &wanted(1280, 720), SHORT).await.unwrap());
    assert_eq!(server.get("/api/settings/display").await.json()["pending"], true);
    let end = Instant::now() + Duration::from_secs(5);
    while is_pending(&server.app).await {
        assert!(Instant::now() < end, "it never came back");
        tokio::time::sleep(SHORT).await;
    }
    assert_eq!(width_now(&server).await, 1920);
    let calls = ["display_modes: HDMI-1 1280x720@60", "display_modes: HDMI-1 1920x1080@60"];
    assert_eq!(server.pc().calls(), calls);
}

// spec 08 R63
#[tokio::test]
async fn a_confirmation_stops_the_way_back_and_a_second_one_is_no_error() {
    let server = TestServer::start();
    change_for(&server.app, &wanted(1280, 720), SHORT).await.unwrap();
    let confirm = || server.post("/api/settings/display/confirm", json!({}));
    assert_eq!(confirm().await.json(), json!({"ok": true, "confirmed": true}));
    assert_eq!(confirm().await.json(), json!({"ok": true, "confirmed": false}));
    tokio::time::sleep(SHORT * 4).await;
    assert_eq!(width_now(&server).await, 1280);
}

// spec 08 R64
#[tokio::test]
async fn the_way_back_is_the_last_confirmed_mode_also_after_a_refusal() {
    let server = TestServer::start();
    let revert = || server.post("/api/settings/display/revert", json!({}));
    assert_eq!(ask(&server, 1280, 720).await.1["changed"], true);
    assert_eq!(ask(&server, 1000, 1000).await.0, StatusCode::BAD_REQUEST);
    server.pc().refuse("display_modes", true);
    assert_eq!(ask(&server, 3840, 2160).await.0, StatusCode::INTERNAL_SERVER_ERROR);
    server.pc().refuse("display_modes", false);
    assert!(is_pending(&server.app).await, "the first change still goes back");
    assert_eq!(ask(&server, 3840, 2160).await.1["changed"], true);
    assert_eq!(revert().await.json(), json!({"ok": true, "reverted": true}));
    assert_eq!(width_now(&server).await, 1920);
    assert_eq!(revert().await.json(), json!({"ok": true, "reverted": false}));
}

// spec 08 R65
#[tokio::test]
async fn only_a_confirmed_mode_is_written() {
    let server = TestServer::start();
    let file = server.app.paths.config_file("display.json");
    ask(&server, 1280, 720).await;
    assert!(!file.exists());
    server.post("/api/settings/display/confirm", json!({})).await;
    let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written, json!({"width": 1280, "height": 720, "rate": 60.0, "output": "HDMI-1"}));
}

// spec 08 R67
#[tokio::test]
async fn a_mode_is_kept_by_the_system_once_confirmed() {
    let server = TestServer::on(Os::Windows);
    ask(&server, 1280, 720).await;
    assert_eq!(server.pc().calls(), ["display_modes: HDMI-1 1280x720@60"]);
    server.post("/api/settings/display/confirm", json!({})).await;
    assert_eq!(server.pc().calls()[1..], ["display_modes: HDMI-1 1280x720@60, kept"]);
}

// spec 08 R65, R68
#[tokio::test]
async fn a_wake_puts_the_confirmed_mode_back() {
    let server = TestServer::start();
    let file = server.app.paths.config_file("display.json");
    // As the present edition writes it.
    let write = |width: u32, height: u32, output: &str| {
        let text = format!(
            "{{\n  \"width\": {width},\n  \"height\": {height},\n  \"rate\": 60.0,\n  \"output\": \"{output}\"\n}}\n"
        );
        fs::write(&file, text).unwrap();
    };
    let calls = || server.pc().calls().len();
    restore_confirmed(&server.app).await;
    fs::write(&file, "not a mode").unwrap();
    restore_confirmed(&server.app).await;
    write(1280, 720, "DP-9");
    restore_confirmed(&server.app).await;
    write(640, 480, "HDMI-1");
    restore_confirmed(&server.app).await;
    write(1920, 1080, "HDMI-1");
    restore_confirmed(&server.app).await;
    assert_eq!(calls(), 0, "no file, not a mode, another screen, not offered, already on");
    write(1280, 720, "HDMI-1");
    restore_confirmed(&server.app).await;
    assert_eq!((calls(), width_now(&server).await), (1, json!(1280)));
    ask(&server, 3840, 2160).await;
    restore_confirmed(&server.app).await;
    assert_eq!(calls(), 2, "a change that waits is left alone");
}

// spec 08 R69
#[tokio::test]
async fn no_screen_is_a_page_without_modes() {
    let server = TestServer::start();
    let empty = json!({"output": "", "modes": [], "current": null, "backend": "", "pending": false,
        "revert_secs": 12});
    server.pc().happen("screen-gone", &json!({"gone": true})).unwrap();
    assert_eq!(server.get("/api/settings/display").await.json(), empty);
    assert_eq!(ask(&server, 1280, 720).await.0, StatusCode::SERVICE_UNAVAILABLE);
    server.pc().refuse("display_modes", true);
    assert_eq!(server.get("/api/settings/display").await.json(), empty);
}

// spec 08 R69
#[tokio::test]
async fn only_a_listed_size_is_taken() {
    let server = TestServer::start();
    let file = server.app.paths.config_file("ui-scale.json");
    let scale = async || server.get("/api/settings/display/scale").await.json()["scale"].clone();
    assert_eq!(scale().await, 1.0);
    for text in [r#"{"scale": 3}"#, "nonsense"] {
        fs::write(&file, text).unwrap();
        assert_eq!(scale().await, 1.0, "{text}");
    }
    let set = |scale: f64| server.post("/api/settings/display/scale", json!({"scale": scale}));
    let refused = set(7.0).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.json()["detail"], "Scale must be one of 90 %, 100 %, 125 %, 150 %.");
    assert_eq!(set(1.25).await.json(), json!({"ok": true, "scale": 1.25}));
    assert_eq!(scale().await, 1.25);
}

/// Puts every mode on after `takes`, and then gives `answer`.
struct Slow {
    current: Mutex<DisplayMode>,
    takes: Duration,
    answer: platform::Result<()>,
}

fn full_hd() -> DisplayMode {
    DisplayMode { width: 1920, height: 1080, rate: 60.0, id: None }
}

impl DisplayModes for Slow {
    fn state(&self) -> platform::Result<Option<DisplayState>> {
        let current = Some(self.current.lock().unwrap().clone());
        let modes = vec![full_hd(), DisplayMode { width: 1280, height: 720, ..full_hd() }];
        Ok(Some(DisplayState { output: "HDMI-1".to_owned(), modes, current, tool: "xrandr" }))
    }

    fn apply(&self, _output: &str, mode: &DisplayMode, _keep: bool) -> platform::Result<()> {
        thread::sleep(self.takes);
        *self.current.lock().unwrap() = mode.clone();
        self.answer.clone()
    }
}

fn app_with(server: &TestServer, takes: Duration, answer: platform::Result<()>) -> App {
    let roots = server.app.paths.roots().clone();
    let mut machine = platform::fake(&roots.data, Os::Linux);
    machine.display_modes = Arc::new(Slow { current: Mutex::new(full_hd()), takes, answer });
    App::new(roots, Config::from(|_| None, "v1.2.3"), machine)
}

async fn width_of(app: &App) -> u32 {
    state(app).await.unwrap().current.unwrap().width
}

// spec 08 R63
#[tokio::test]
async fn a_page_that_leaves_during_the_change_does_not_take_the_way_back_with_it() {
    let server = TestServer::start();
    let app = app_with(&server, SHORT * 4, Ok(()));
    let router = crate::server::router(app.clone());
    let ask = |path: &str, body: Value| {
        let request = axum::http::Request::post(format!("/api/settings/display/{path}"))
            .header("host", "127.0.0.1:8765")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        tower::ServiceExt::oneshot(router.clone(), request)
    };
    let mode = json!({"width": 1280, "height": 720, "rate": 60});
    assert!(tokio::time::timeout(SHORT, ask("mode", mode)).await.is_err(), "dropped too late");
    tokio::time::sleep(SHORT).await;
    assert!(is_pending(&app).await, "nothing would go back");
    assert_eq!(width_of(&app).await, 1280);

    assert!(tokio::time::timeout(SHORT, ask("confirm", json!({}))).await.is_err(), "dropped too late");
    assert!(!is_pending(&app).await);
    assert!(app.paths.config_file("display.json").exists());
}

// spec 08 R63
#[tokio::test]
async fn a_change_that_took_too_long_goes_back_too() {
    let server = TestServer::start();
    let app = app_with(&server, Duration::ZERO, Err(platform::Error::TimedOut));
    assert!(change_for(&app, &wanted(1280, 720), SHORT * 4).await.is_err());
    assert_eq!(width_of(&app).await, 1280, "the order had passed");
    assert!(is_pending(&app).await);
    assert!(revert(&app).await.is_err());
    assert!(is_pending(&app).await, "a way back that failed is tried again by the timer");
    tokio::time::sleep(SHORT * 8).await;
    assert_eq!((is_pending(&app).await, width_of(&app).await), (false, 1920));

    let abandoned = Error::refused(StatusCode::GATEWAY_TIMEOUT, "");
    assert!(may_have_passed(&abandoned) && !may_have_passed(&Error::unavailable("")));
}

// spec 08 R65, R67
#[tokio::test]
async fn a_confirmation_that_cannot_be_written_still_keeps_the_mode() {
    let server = TestServer::on(Os::Windows);
    fs::create_dir(server.app.paths.config_file("display.json")).unwrap();
    ask(&server, 1280, 720).await;
    let answer = server.post("/api/settings/display/confirm", json!({})).await;
    assert_eq!(answer.json(), json!({"ok": true, "confirmed": true}));
    assert_eq!(server.pc().calls()[1..], ["display_modes: HDMI-1 1280x720@60, kept"]);
}
