//! The real program on a fake PC, seen from outside: start, answer, cut, start again.
//!
//! The games are `gamecore fake-game`: real processes, which outlive a server that is cut.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::{
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tempfile::TempDir;

const START_LIMIT: Duration = Duration::from_secs(20);

struct Running {
    process: Child,
    address: String,
}

impl Running {
    /// On the folder of the player `data`, which outlives the server.
    fn start(data: &Path) -> Self {
        Self::start_with(data, &[])
    }

    fn start_with(data: &Path, more: &[(&str, &str)]) -> Self {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let process = Command::new(env!("CARGO_BIN_EXE_gamecore"))
            .arg("serve")
            .env("GAMECORE_FAKE", "linux")
            .env("GAMECORE_PATH", Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
            .env("GAMECORE_DATA", data)
            .env("GAMECORE_BACKEND_PORT", port.to_string())
            .env("HOME", data)
            .env("USERPROFILE", data)
            .env_remove("NOTIFY_SOCKET")
            .envs(more.iter().copied())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let running = Self { process, address: format!("http://127.0.0.1:{port}") };
        let end = Instant::now() + START_LIMIT;
        while ureq::get(format!("{}/api/ready", running.address)).call().is_err() {
            assert!(Instant::now() < end, "the server does not get ready");
            std::thread::sleep(Duration::from_millis(10));
        }
        running
    }

    fn get(&self, path: &str) -> Value {
        let mut answer = ureq::get(format!("{}{path}", self.address)).call().unwrap();
        answer.body_mut().read_json().unwrap()
    }

    fn post(&self, path: &str, body: &Value) -> Value {
        let mut answer = ureq::post(format!("{}{path}", self.address)).send_json(body).unwrap();
        answer.body_mut().read_json().unwrap()
    }

    /// As a power cut or a crash ends it: nothing is tidied.
    fn cut(mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn a_server_that_was_cut_starts_again_on_the_same_folder() {
    let data = TempDir::new().unwrap();
    let server = Running::start(data.path());
    assert_eq!(server.get("/api/ready")["steps"]["database"], "done");
    let volume = json!({"volume": 12});
    assert_eq!(server.post("/api/settings/audio/volume", &volume), json!({"ok": true, "volume": 12}));
    server.cut();
    let server = Running::start(data.path());
    assert_eq!(server.get("/api/ready")["ready"], true);
}

/// Three to five times the budgets of `docs/architecture`, for a build without optimisation: a machine of GitHub
/// needs more than 15 ms for `/systems`, where the released build has 5. One quick time is the
/// proof: the others say how busy this PC is.
#[test]
fn two_thousand_games_are_there_at_once() {
    let console = Console::new("");
    for number in 0..2000 {
        std::fs::write(console.data.path().join(format!("emu/homebrew/Game {number}.nes")), "rom").unwrap();
    }
    let is_quick = |limit: u64, work: &dyn Fn()| {
        (0..30).any(|_| {
            let start = Instant::now();
            work();
            start.elapsed() < Duration::from_millis(limit)
        })
    };
    assert!(is_quick(900, &|| drop(console.server())), "start to ready");
    let server = console.server();
    assert!(is_quick(25, &|| assert_eq!(server.get("/api/systems")[0]["gameCount"], 2001)), "/systems");
    assert!(is_quick(60, &|| drop(server.get("/api/games?systems=all"))), "every game");
}

#[test]
fn a_folder_that_is_not_there_is_not_made() {
    let above = TempDir::new().unwrap();
    let data = above.path().join("unplugged");
    let ended = Command::new(env!("CARGO_BIN_EXE_gamecore"))
        .env("GAMECORE_FAKE", "linux")
        .env("GAMECORE_DATA", &data)
        .output()
        .unwrap();
    assert_eq!(ended.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&ended.stderr).contains("unplugged"));
    assert!(!data.exists());
}

/// A player's folder with one game, and what that game leaves behind.
struct Console {
    data: TempDir,
    wishes: String,
}

impl Console {
    fn new(wishes: &str) -> Self {
        let data = TempDir::new().unwrap();
        let rom = data.path().join("emu/homebrew/a.nes");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::create_dir_all(data.path().join("config")).unwrap();
        std::fs::write(rom, "rom").unwrap();
        // No pack has this name: nothing but the test says how the game ends.
        let grid = json!([{"id": "homebrew", "type": "emulator", "label": "Homebrew", "romsPath": "emu/homebrew/",
            "path": env!("CARGO_BIN_EXE_gamecore"), "args": "fake-game"}]);
        std::fs::write(data.path().join("config/systems.json"), grid.to_string()).unwrap();
        let wishes = format!("{wishes},beat={}", data.path().join("beat").display());
        Self { data, wishes }
    }

    fn server(&self) -> Running {
        Running::start_with(self.data.path(), &[("GAMECORE_FAKE_GAME", &self.wishes)])
    }

    /// Ends itself at this point, as if the power had gone.
    fn server_cut_at(&self, point: &str) -> Running {
        let more = [("GAMECORE_FAKE_GAME", self.wishes.as_str()), ("GAMECORE_CRASH_AT", point)];
        Running::start_with(self.data.path(), &more)
    }

    fn game(&self) -> Value {
        json!({"system_id": "homebrew", "rom_path": self.data.path().join("emu/homebrew/a.nes")})
    }

    fn beat(&self) -> String {
        std::fs::read_to_string(self.data.path().join("beat")).unwrap_or_default()
    }

    /// Whether the game runs now: neither ended nor frozen.
    fn is_playing(&self) -> bool {
        let before = self.beat();
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
            if self.beat() != before {
                return true;
            }
        }
        false
    }

    fn has_session_file(&self) -> bool {
        self.data.path().join("config/session.json").exists()
    }
}

/// Asks for something the server is cut in the middle of.
fn cut_by(mut server: Running, path: &str, body: &Value) {
    assert!(ureq::post(format!("{}{path}", server.address)).send_json(body).is_err(), "it was not cut");
    assert_eq!(server.process.wait().unwrap().code(), Some(99));
}

const LAUNCH: &str = "/api/games/launch";
const KILL: &str = "/api/games/kill";
const SESSION: &str = "/api/games/session";

// spec 05 R23, R26, R27
#[test]
fn a_real_game_is_started_frozen_woken_and_ended() {
    let console = Console::new("leaves");
    let server = console.server();
    assert_eq!(server.post(LAUNCH, &console.game())["ok"], true);
    assert!(console.is_playing());
    server.post("/api/games/background", &Value::Null);
    assert!(!console.is_playing(), "it was not frozen");
    server.post("/api/games/foreground", &Value::Null);
    assert!(console.is_playing(), "it stayed frozen");
    server.post("/api/games/background", &Value::Null);
    assert_eq!(server.post(KILL, &Value::Null), json!({"ok": true}));
    assert!(!console.is_playing());
    assert_eq!(server.get(SESSION), json!({}));
    assert!(!console.has_session_file());
}

// spec 05 R35, R37, R38, R76
#[test]
fn a_game_is_found_again_wherever_the_server_was_cut_in_its_launch() {
    for point in ["launch:spawned", "launch:saved"] {
        let console = Console::new("");
        cut_by(console.server_cut_at(point), LAUNCH, &console.game());
        assert!(console.is_playing(), "{point}: the game ended with its server");
        let server = console.server();
        let session = server.get(SESSION);
        assert_eq!(
            (&session["game_key"], &session["state"]),
            (&json!("a.nes"), &json!("foreground")),
            "{point}"
        );
        assert_eq!(server.post(KILL, &json!({})), json!({"ok": true}));
        assert!(!console.is_playing(), "{point}: it runs on, known to nobody");
        assert!(!console.has_session_file());
    }
}

// spec 05 R35
#[test]
fn a_launch_that_was_cut_before_the_start_leaves_nothing() {
    let console = Console::new("");
    cut_by(console.server_cut_at("launch:intent"), LAUNCH, &console.game());
    assert!(console.has_session_file());
    let server = console.server();
    assert_eq!(server.get(SESSION), json!({}));
    assert!(!console.has_session_file());
    assert_eq!(server.post(LAUNCH, &console.game())["ok"], true);
    server.post(KILL, &Value::Null);
}

// spec 05 R24, R37
#[test]
fn a_server_cut_as_it_froze_a_game_gives_it_back() {
    let console = Console::new("");
    let server = console.server_cut_at("suspend:frozen");
    server.post(LAUNCH, &console.game());
    cut_by(server, "/api/games/background", &Value::Null);
    assert!(!console.is_playing());
    let server = console.server();
    assert_eq!(server.get(SESSION)["state"], "foreground");
    assert!(console.is_playing(), "it is said to run, and is frozen");
    server.post(KILL, &Value::Null);
    assert!(!console.is_playing());
}

// spec 05 R35
#[test]
fn a_server_cut_as_it_ended_a_game_starts_clean() {
    for point in ["ending:asked", "ending:ended", "ending:released", "ending:forgotten"] {
        let console = Console::new("");
        let server = console.server_cut_at(point);
        server.post(LAUNCH, &console.game());
        cut_by(server, KILL, &Value::Null);
        let server = console.server();
        // Asked and not ended: it is still there, and can be closed.
        let is_left = point == "ending:asked";
        assert_eq!(server.get(SESSION).get("game_key").is_some(), is_left, "{point}");
        server.post(KILL, &Value::Null);
        assert!(!console.is_playing() && !console.has_session_file(), "{point}");
        assert_eq!(server.post(LAUNCH, &console.game())["ok"], true, "{point}");
        server.post(KILL, &Value::Null);
    }
}

// spec 05 R35, R37
#[test]
fn a_suspended_game_is_still_suspended_after_a_restart() {
    let console = Console::new("");
    let server = console.server();
    server.post(LAUNCH, &console.game());
    assert!(console.is_playing());
    let held = server.post("/api/games/background", &Value::Null);
    server.cut();
    let server = console.server();
    assert_eq!(server.get(SESSION)["background"], held["background"]);
    assert!(!console.is_playing());
    // The same number: the saves placed for it are filed under it.
    assert_eq!(server.post("/api/games/foreground", &json!({"session": 1}))["session"], 1);
    assert!(console.is_playing());
    server.post(KILL, &Value::Null);
}
