//! The real program on a fake PC, seen from outside: start, answer, cut, start again.
//!
//! The launch adds here what needs a real server and `gamecore fake-game`: launch, freeze, close, sleep,
//! adoption after a cut.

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
