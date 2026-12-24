use std::{fs, sync::Mutex};

use platform::{Os, fake::Controls};
use serde_json::Value;
use tokio::{sync::broadcast::Receiver, task::JoinHandle};

use super::*;
use crate::{
    bezels::tests::{USUAL, png, write},
    foundation::GameKey,
    launch::SessionState,
    server::testing::TestServer,
};

const GEOMETRY: &str = r#"{"nes": {"wm_class": {"linux": ["fceux"]}}, "snes": {"wm_class": {"linux": ["snes9x"]},
    "hole": {"x": 240, "y": 0, "w": 1440, "h": 1080}}}"#;
const RUN: RunId = RunId(1);

/// A server where one session is moved by the test.
struct Trial {
    server: TestServer,
    stage: Arc<Mutex<Option<bool>>>,
    events: Receiver<Arc<str>>,
}

fn row(system: &str, game: &str, kind: SessionKind) -> SessionRow {
    SessionRow {
        game: GameKey { game_key: game.to_owned(), system_id: SystemId::parse(system).unwrap() },
        rom_path: String::new(),
        session: RUN,
        state: SessionState::Foreground,
        kind,
    }
}

impl Trial {
    fn new() -> Self {
        let server = TestServer::on(Os::Linux);
        write(&server.app.paths.config(), "overlays.json", GEOMETRY);
        write(&server.app.paths.overlays(), "nes.png", png(USUAL));
        let events = server.app.events.subscribe();
        Self { server, stage: Arc::new(Mutex::new(Some(true))), events }
    }

    fn pc(&self) -> Arc<Controls> {
        self.server.pc()
    }

    /// In front, behind, or gone.
    fn set(&self, stage: Option<bool>) {
        *self.stage.lock().unwrap() = stage;
    }

    fn follow(&self, row: SessionRow) -> JoinHandle<()> {
        let (app, stage) = (self.server.app.clone(), self.stage.clone());
        tokio::spawn(async move {
            let now = || match *stage.lock().unwrap() {
                Some(true) => Stage::Front(row.clone()),
                Some(false) => Stage::Behind,
                None => Stage::Gone,
            };
            follow(&app, RUN, now).await;
        })
    }

    async fn event(&mut self) -> (String, Value) {
        let frame = tokio::time::timeout(Duration::from_secs(10), self.events.recv()).await.unwrap().unwrap();
        let mut frame: Value = serde_json::from_str(&frame).unwrap();
        (frame["event"].as_str().unwrap().to_owned(), frame["data"].take())
    }

    async fn expect(&mut self, name: &str) -> Value {
        let (event, data) = self.event().await;
        assert_eq!(event, name);
        data
    }

    async fn stays_quiet(&mut self) {
        tokio::time::sleep(LOOK_EVERY * 3).await;
        assert!(self.events.try_recv().is_err());
    }

    fn happen(&self, body: Value) {
        self.pc().happen("bezel-window", &body).unwrap();
    }

    /// Three pieces of work that hang until the answer is dropped: no other of the family gets a thread.
    async fn hang_the_workers(&self, limit: Duration) -> Vec<std::sync::mpsc::Sender<()>> {
        let (held, hangs): (Vec<_>, Vec<_>) = (0..3).map(|_| std::sync::mpsc::channel::<()>()).unzip();
        let (begun, mut begins) = mpsc::unbounded_channel();
        for hang in hangs {
            let (app, begun) = (self.server.app.clone(), begun.clone());
            let work = move || {
                begun.send(()).unwrap();
                Ok::<_, Error>(hang.recv().is_ok())
            };
            tokio::spawn(async move { app.workers.run("bezels", limit, work).await.is_ok() });
        }
        for _ in 0..3 {
            begins.recv().await.unwrap();
        }
        held
    }

    fn watches(&self) -> usize {
        self.pc().calls().iter().filter(|call| call.contains("watch ")).count()
    }
}

fn game() -> SessionRow {
    row("nes", "Blue Quest.nes", SessionKind::Game)
}

#[tokio::test]
async fn a_bezel_comes_with_the_window_and_leaves_with_the_game() {
    let mut trial = Trial::new();
    let follow = trial.follow(game());
    let data = trial.expect("bezel:show").await;
    let expected = json!({"system_id": "nes", "rect": {"x": 240, "y": 0, "w": 1440, "h": 1080},
        "asset": "/assets/overlays/nes.png", "source": "system", "space": {"w": 1920, "h": 1080}});
    assert_eq!(data, expected);
    let again = shown(&trial.server.app).unwrap().to_frame();
    assert_eq!(
        serde_json::from_str::<Value>(&again).unwrap(),
        json!({"event": "bezel:show", "data": expected})
    );

    // Asked twice: one watch.
    attach(&trial.server.app, RUN).await;
    trial.set(None);
    assert_eq!(trial.expect("bezel:stop").await, json!({}));
    follow.await.unwrap();
    assert!(shown(&trial.server.app).is_none());
    assert_eq!(trial.watches(), 1);
    assert!(lock(&trial.server.app.bezels.followed).is_empty());
}

#[tokio::test]
async fn a_suspended_game_takes_its_bezel_along_and_gets_the_present_one_back() {
    let mut trial = Trial::new();
    let _follow = trial.follow(game());
    trial.expect("bezel:show").await;
    trial.set(Some(false));
    trial.expect("bezel:stop").await;
    trial.stays_quiet().await;
    // Changed from the options, while the game waited.
    let own = platform::Rect { x: 30, y: 0, w: 132, h: 108 };
    write(&trial.server.app.paths.overlays(), "nes/Blue Quest (USA).png", png(own));
    trial.set(Some(true));
    assert_eq!(trial.expect("bezel:show").await["source"], "game");
}

// spec 05 R74
#[tokio::test]
async fn a_game_that_stops_while_its_bezel_is_looked_for_never_shows_one() {
    let mut trial = Trial::new();
    trial.set(None);
    trial.follow(game()).await.unwrap();
    trial.stays_quiet().await;
    assert_eq!(trial.watches(), 0);
}

// spec 05 R74
#[tokio::test]
async fn a_game_suspended_while_its_window_is_looked_for_shows_no_bezel() {
    let mut trial = Trial::new();
    trial.happen(json!({"ready": false}));
    let _follow = trial.follow(game());
    while trial.watches() == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    trial.set(Some(false));
    trial.happen(json!({"ready": true}));
    trial.stays_quiet().await;
    trial.set(Some(true));
    trial.expect("bezel:show").await;
}

// spec 05 R74
#[tokio::test]
async fn a_game_suspended_while_its_place_is_written_down_takes_its_bezel_along() {
    let mut trial = Trial::new();
    let _follow = trial.follow(row("snes", "a.sfc", SessionKind::Game));
    trial.expect("bezel:show").await;
    let held = trial.hang_the_workers(Duration::from_secs(60)).await;
    let drawn =
        json!({"drawn": {"x": 28, "y": 0, "w": 136, "h": 108}, "size": {"x": 0, "y": 0, "w": 192, "h": 108}});
    trial.happen(drawn.clone());
    trial.happen(drawn);
    tokio::time::sleep(LOOK_EVERY).await;
    trial.set(Some(false));
    // At once, and not when the disk has answered.
    let stop = tokio::time::timeout(LOOK_EVERY * 5, trial.expect("bezel:stop")).await;
    assert!(stop.is_ok());
    drop(held);
    trial.stays_quiet().await;
}

#[tokio::test]
async fn a_disk_that_wakes_up_slowly_delays_the_bezel_and_does_not_lose_it() {
    let mut trial = Trial::new();
    let limit = Duration::from_secs(1);
    let held = trial.hang_the_workers(limit).await;
    // Given up from now on: the next one is refused at once.
    tokio::time::sleep(limit + LOOK_EVERY).await;
    let _follow = trial.follow(game());
    trial.stays_quiet().await;
    drop(held);
    trial.expect("bezel:show").await;
}

// spec 05 R74
#[tokio::test]
async fn a_follow_that_is_dropped_takes_the_bezel_away() {
    let mut trial = Trial::new();
    let follow = trial.follow(game());
    trial.expect("bezel:show").await;
    follow.abort();
    trial.expect("bezel:stop").await;
}

#[tokio::test]
async fn the_end_of_an_old_game_leaves_the_bezel_of_the_next() {
    let trial = Trial::new();
    let app = &trial.server.app;
    *lock(&app.bezels.shown) = Some((RunId(2), json!({})));
    drop(Followed { app, run: RUN });
    assert!(shown(app).is_some());
}

// spec 05 R72
#[tokio::test]
async fn several_windows_end_the_bezel_until_the_game_comes_back() {
    let mut trial = Trial::new();
    let _follow = trial.follow(game());
    trial.expect("bezel:show").await;
    trial.happen(json!({"end": "several"}));
    trial.expect("bezel:stop").await;
    trial.stays_quiet().await;
    assert_eq!(trial.watches(), 1);
}

#[tokio::test]
async fn a_start_screen_that_closes_is_followed_by_the_window_of_the_game() {
    let mut trial = Trial::new();
    let _follow = trial.follow(game());
    trial.expect("bezel:show").await;
    trial.happen(json!({"end": "gone"}));
    trial.expect("bezel:stop").await;
    trial.expect("bezel:show").await;
}

// spec 05 R73
#[tokio::test]
async fn focus_is_told_to_the_page() {
    let mut trial = Trial::new();
    let _follow = trial.follow(game());
    trial.expect("bezel:show").await;
    trial.happen(json!({"active": false}));
    assert_eq!(trial.expect("bezel:focus").await, json!({"active": false}));
    trial.happen(json!({"active": true}));
    assert_eq!(trial.expect("bezel:focus").await, json!({"active": true}));
}

// spec 05 R67
#[tokio::test]
async fn nothing_is_watched_for_what_has_no_bezel() {
    let mut trial = Trial::new();
    let choices = r#"{"nes": {"bluequest": "off"}}"#;
    fs::write(trial.server.app.paths.config_file("bezel-choices.json"), choices).unwrap();
    write(&trial.server.app.paths.overlays(), "unnamed.png", png(USUAL));
    for row in [
        game(),
        row("gba", "a.gba", SessionKind::Game),
        row("unnamed", "a.bin", SessionKind::Game),
        // The emulator's own settings, and an application.
        row("nes", "nes:settings", SessionKind::Game),
        row("nes", "nes", SessionKind::App),
    ] {
        trial.set(Some(true));
        let follow = trial.follow(row);
        trial.stays_quiet().await;
        trial.set(None);
        follow.await.unwrap();
    }
    assert_eq!(trial.watches(), 0);
}

// spec 05 R69
#[tokio::test]
async fn bars_move_to_where_the_game_is_drawn_and_stay_there() {
    let mut trial = Trial::new();
    let row = row("snes", "a.sfc", SessionKind::Game);
    let follow = trial.follow(row.clone());
    assert_eq!(trial.expect("bezel:show").await["rect"]["x"], 240);
    let drawn = json!({"drawn": {"x": 560, "y": 0, "w": 2720, "h": 2160}, "size": {"x": 0, "y": 0, "w": 3840, "h": 2160}});
    trial.happen(drawn.clone());
    trial.happen(drawn);
    let moved = json!({"x": 280, "y": 0, "w": 1360, "h": 1080});
    let data = trial.expect("bezel:show").await;
    assert_eq!((&data["rect"], &data["source"]), (&moved, &json!("declared")));
    trial.set(None);
    trial.expect("bezel:stop").await;
    follow.await.unwrap();

    trial.set(Some(true));
    let _follow = trial.follow(row);
    assert_eq!(trial.expect("bezel:show").await["rect"], moved);
}

// spec 05 R70
#[test]
fn only_bars_ask_for_samples() {
    let trial = Trial::new();
    let samples = |system| {
        plan_now(&trial.server.app, &SystemId::parse(system).unwrap(), "a.rom").unwrap().watch.samples_at
    };
    assert_eq!(samples("snes"), SAMPLES_AT);
    assert!(samples("nes").is_empty());
}
