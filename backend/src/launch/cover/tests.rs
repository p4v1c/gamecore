use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError, atomic::AtomicUsize, atomic::Ordering},
};

use platform::{Cancel, GameWindows, Picture, Present};
use serde_json::{Value, json};

use super::*;
use crate::{
    foundation::SystemId,
    launch::start,
    packs::{PortScript, TileFullscreen},
    server::testing::TestServer,
};

const BLACK: u8 = 0;
/// Not one flat colour, so it is painted.
const PAINTED: u8 = 90;

/// The windows of a game, as a test tells them.
#[derive(Default)]
struct Told {
    /// The brightness of each picture grabbed; the last one stays.
    pictures: Mutex<VecDeque<Look<u8>>>,
    covers: Mutex<Option<Look<bool>>>,
    titles: Mutex<Vec<String>>,
    given_back: AtomicUsize,
    /// Which windows each question was about.
    asked: Mutex<Vec<Fullscreen>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl GameWindows for Told {
    fn present(&self, _: &dyn Tree, _: &Present, _: &Cancel) -> platform::Result<bool> {
        Ok(true)
    }
    fn activate(&self, _: &dyn Tree, _: &Fullscreen) -> platform::Result<bool> {
        Ok(true)
    }
    fn raise_interface(&self) -> platform::Result<bool> {
        Ok(true)
    }
    fn minimise(&self, _: &dyn Tree) -> platform::Result<()> {
        Ok(())
    }
    fn has_window(&self, _: &dyn Tree, how: &Fullscreen) -> Look<bool> {
        lock(&self.asked).push(how.clone());
        Look::Got(true)
    }
    fn titles(&self, _: &dyn Tree, _: &Fullscreen) -> Look<Vec<String>> {
        Look::Got(lock(&self.titles).clone())
    }
    fn covers_screen(&self, _: &dyn Tree, how: &Fullscreen) -> Look<bool> {
        lock(&self.asked).push(how.clone());
        lock(&self.covers).unwrap_or(Look::Got(true))
    }
    fn grab(&self, _: &dyn Tree, how: &Fullscreen, width: u32, height: u32) -> Look<Picture> {
        lock(&self.asked).push(how.clone());
        let mut pictures = lock(&self.pictures);
        let next = if pictures.len() > 1 { pictures.pop_front() } else { pictures.front().copied() };
        let bright = match next.unwrap_or(Look::NotYet) {
            Look::Got(bright) => bright,
            Look::NotYet => return Look::NotYet,
            Look::Unreadable => return Look::Unreadable,
        };
        let shade = |at: u32| if bright == BLACK { 0 } else { bright + (at % 7) as u8 * 16 };
        Look::Got(Picture { width, height, rgb: (0..width * height * 3).map(shade).collect() })
    }
    fn release_grabs(&self) {
        self.given_back.fetch_add(1, Ordering::SeqCst);
    }
    fn park_pointer(&self) -> platform::Result<()> {
        Ok(())
    }
}

fn game(kind: PlanKind, launch: Value) -> LaunchPlan {
    let pack = json!({"id": "nes", "kind": "emulator", "label": "NES", "platform": "NES", "color": "#112233",
        "launch": launch});
    LaunchPlan {
        game: GameKey { game_key: "a.nes".into(), system_id: SystemId::parse("nes").unwrap() },
        kind,
        label: "NES".into(),
        pack: Some(Arc::new(serde_json::from_value(pack).unwrap())),
        rom: None,
        program: "/bin/emu".into(),
        args: Vec::new(),
        env: Default::default(),
        folder: None,
        as_user: false,
        fullscreen: Some(TileFullscreen {
            wm_class: Vec::new(),
            timeout_s: 30,
            ignore: vec!["steam.exe".into()],
        }),
        port: None,
    }
}

/// Starts a game of a pack with this `launch`, and gives the reason its cover leaves for, how long it stayed
/// and the time told to the shell. `play` is what happens meanwhile.
async fn cover_of(
    windows: Arc<Told>,
    kind: PlanKind,
    launch: Value,
    play: impl AsyncFnOnce(&TestServer, &App),
) -> (String, Duration, Value) {
    let server = TestServer::start();
    let mut machine = server.app.machine.clone();
    machine.game_windows = windows;
    let config = crate::foundation::config::Config::from(|_| None, "v1");
    let app = App::new(server.app.paths.roots().clone(), config, machine);
    let mut client = app.events.subscribe();
    let plan = game(kind, launch);
    start(&app, plan).await.unwrap();
    let begin = Instant::now();
    play(&server, &app).await;
    let mut told = Value::Null;
    loop {
        let frame: Value = serde_json::from_str(&client.recv().await.unwrap()).unwrap();
        match frame["event"].as_str().unwrap() {
            "game:loading" => told = frame["data"]["timeout_s"].clone(),
            "game:ready" => return (frame["data"]["reason"].as_str().unwrap().into(), begin.elapsed(), told),
            _ => {}
        }
    }
}

fn shown(pictures: &[Look<u8>]) -> Arc<Told> {
    Arc::new(Told { pictures: Mutex::new(pictures.iter().copied().collect()), ..Told::default() })
}

async fn nothing(_: &TestServer, _: &App) {}

fn titled(wanted: &str) -> Value {
    json!({"ready": {"title": wanted, "timeoutSec": 3, "handOverSec": 2}})
}

// spec 05 R48, R49
#[tokio::test]
async fn it_leaves_on_the_first_picture_of_the_game() {
    let windows = shown(&[Look::NotYet, Look::Got(BLACK), Look::Got(PAINTED)]);
    let (reason, _, told) = cover_of(windows.clone(), PlanKind::Game, json!({}), nothing).await;
    assert_eq!((reason.as_str(), told), ("painted", json!(45.0)));
    assert_eq!(windows.given_back.load(Ordering::SeqCst), 1);
}

// spec 05 R47
#[tokio::test]
async fn without_a_signal_it_leaves_at_its_ceiling() {
    let windows = shown(&[Look::Got(PAINTED)]);
    let (reason, stayed, _) = cover_of(windows, PlanKind::Game, titled("never"), nothing).await;
    assert_eq!(reason, "timeout");
    assert!(stayed >= Duration::from_secs(2), "{stayed:?}");
}

// spec 05 R47, R50
#[tokio::test]
async fn it_leaves_at_once_when_the_game_ends() {
    let windows = shown(&[Look::Got(PAINTED)]);
    let (reason, stayed, _) = cover_of(windows, PlanKind::Game, titled("never"), async |server, app| {
        server.pc().happen("game-ends", &Value::Null).unwrap();
        crate::launch::ending::finish_the_dead(app).await;
    })
    .await;
    assert_eq!(reason, "ended");
    assert!(stayed < Duration::from_secs(2), "{stayed:?}");
}

// spec 05 R47
#[tokio::test]
async fn a_pattern_that_cannot_be_read_gives_no_cover_and_the_game_starts() {
    let server = TestServer::start();
    let plan = game(PlanKind::Game, titled("("));
    let mut client = server.app.events.subscribe();
    start(&server.app, plan).await.unwrap();
    assert!(client.recv().await.unwrap().contains("standby:exit"));
    assert!(client.recv().await.unwrap().contains("game:started"));
}

// spec 05 R48
#[tokio::test]
async fn after_the_signal_black_then_full_screen_then_the_picture() {
    let windows = shown(&[Look::Got(PAINTED), Look::Got(BLACK), Look::Got(PAINTED)]);
    lock(&windows.titles).push("Game 60 fps".into());
    let black = json!({"ready": {"title": "fps", "handOver": "black", "handOverSec": 5}});
    let (reason, _, told) = cover_of(windows, PlanKind::Game, black, nothing).await;
    assert_eq!((reason.as_str(), told), ("black", json!(90.0)));

    // A window that cannot be read leaves the word of the signal.
    let blind = shown(&[Look::Unreadable]);
    lock(&blind.titles).push("Game 60 fps".into());
    let (reason, stayed, _) = cover_of(blind, PlanKind::Game, titled("fps"), nothing).await;
    assert_eq!(reason, "signal");
    assert!(stayed < Duration::from_secs(2), "{stayed:?}");
}

// spec 05 R48
#[tokio::test]
async fn a_small_window_about_to_grow_is_waited_for() {
    let windows = shown(&[Look::Got(PAINTED)]);
    *lock(&windows.covers) = Some(Look::Got(false));
    let grows = windows.clone();
    let (reason, stayed, _) = cover_of(windows, PlanKind::Game, json!({}), async move |_, _| {
        tokio::time::sleep(Duration::from_millis(600)).await;
        *lock(&grows.covers) = Some(Look::Got(true));
    })
    .await;
    assert_eq!(reason, "painted");
    assert!(stayed >= Duration::from_millis(600), "{stayed:?}");
}

// spec 05 R51
#[tokio::test]
async fn the_loader_of_a_port_is_not_its_game() {
    let loader = Look::Got(PAINTED);
    let windows = shown(&[loader, loader, loader, Look::Got(BLACK), Look::Got(PAINTED)]);
    let (reason, stayed, told) = cover_of(windows, PlanKind::Port, json!({}), nothing).await;
    assert_eq!((reason.as_str(), told), ("painted", json!(180.0)));
    assert!(stayed >= Duration::from_millis(900), "{stayed:?}");
}

// spec 05 R56
#[tokio::test]
async fn the_box_of_a_store_is_never_taken_for_the_game() {
    let windows = shown(&[Look::Got(PAINTED)]);
    let named = json!({"ready": {"wmClass": ["game"], "timeoutSec": 3, "handOverSec": 2}});
    let (reason, ..) = cover_of(windows.clone(), PlanKind::Game, named, nothing).await;
    assert_eq!(reason, "painted");
    let asked = lock(&windows.asked);
    assert_eq!(asked.first().unwrap().classes, ["game"]);
    assert!(asked.len() >= 3 && asked.iter().all(|how| how.ignore == ["steam.exe"]), "{asked:?}");
}

// spec 05 R51
#[test]
fn a_port_may_say_when_its_game_draws() {
    let server = TestServer::start();
    let folder = server.app.paths.roots().data.join("[PC]");
    std::fs::create_dir_all(&folder).unwrap();
    let script = folder.join("Comet.sh");
    let cover = |header: &str| {
        std::fs::write(&script, format!("#!/bin/sh allowed\n{header}\n")).unwrap();
        let port = PortScript { path: script.clone(), sha256: None, saves: Vec::new() };
        let plan = LaunchPlan { port: Some(port), ..game(PlanKind::Port, titled("of the pack")) };
        Cover::new(&server.app, &plan).unwrap()
    };
    let mut line = cover("# gamecore-ready-log: comet.log\n# gamecore-ready-match: Level [0-9]+");
    let Signal::Line(cursor) = &mut line.signal else { panic!("its log is not read") };
    assert!(!cursor.has_line());
    std::fs::write(folder.join("comet.log"), "Level 1\n").unwrap();
    assert!(cursor.has_line());
    assert_eq!((line.ceiling, line.hand_over_limit), (CEILING, PORT_HAND_OVER));
    assert!(line.hand_over == HandOver::Painted && line.is_black_first);

    let window = "# gamecore-ready-window: comet\n# gamecore-ready-handover:";
    let black = cover(&format!("{window} black\n# gamecore-ready-handover-sec: 7"));
    assert!(matches!(&black.signal, Signal::Window(classes) if classes == &["comet"]));
    assert_eq!((black.ceiling, black.hand_over_limit), (CEILING, Duration::from_secs(7)));
    assert!(black.hand_over == HandOver::Black && !black.is_black_first);
    assert!(!cover(&format!("{window} painted")).is_black_first);

    // Without a word of its own: never those of its console.
    let silent = cover("");
    assert!(matches!(silent.signal, Signal::Nothing) && silent.is_black_first);
    assert_eq!(silent.ceiling, PORT);
}
