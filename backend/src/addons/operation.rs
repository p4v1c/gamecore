//! One install, update or removal at a time, told on `/ws`. Spec 01 §2.7.

use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::command::{Ended, addon_command, follow};
use crate::{
    App,
    foundation::{Error, Event, errors::Result},
};

/// Downloads included.
const LIMIT: Duration = Duration::from_secs(600);
/// For the last words of the command, and its end.
const MARGIN: Duration = Duration::from_secs(30);
/// Lines sent before the screens are waited for. `/ws` closes a client that is 256 events behind.
const LINES_AHEAD: usize = 64;
/// `/ws` closes a client that takes nothing for two seconds: this one is behind it.
const SLOWEST_SCREEN: Duration = Duration::from_secs(3);

/// `[a-z0-9][a-z0-9-]*`: it becomes an argument and the name of a folder.
fn is_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.bytes().next().is_some_and(is_plain) && name.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

/// Answers at once: how it ended is told by `addon:done`, always.
pub fn start(app: &App, action: &'static str, name: String) -> Result<()> {
    if !is_name(&name) {
        return Err(Error::bad_request("invalid addon name"));
    }
    // Asked and taken in one step: two requests of the same instant would both find it free.
    if app.addons.is_busy.swap(true, Ordering::SeqCst) {
        return Err(Error::conflict("another addon operation is running"));
    }
    tokio::spawn(run(app.clone(), action, name));
    Ok(())
}

async fn run(app: App, action: &'static str, name: String) {
    let success = {
        let _busy = Busy(&app.addons.is_busy);
        let (inside, of_worker) = (app.clone(), name.clone());
        let work = move || {
            let command = addon_command(&inside, &[action, &of_worker]);
            let count = Cell::new(0_usize);
            let on_line = |line| {
                count.set(count.get() + 1);
                if count.get().is_multiple_of(LINES_AHEAD) {
                    tell_and_wait(&inside, line);
                } else {
                    tell(&inside, line);
                }
            };
            Ok::<_, Error>(follow(command, LIMIT, &on_line))
        };
        let why = match app.workers.run("addon command", LIMIT + MARGIN, work).await {
            Ok(Ended::Well) => None,
            Ok(Ended::Badly) => Some(String::new()),
            Ok(Ended::TooLate) => Some(format!("{action} timed out.")),
            Ok(Ended::NotStarted(error)) => Some(format!("gamecore-addon CLI unavailable: {error}")),
            Err(error) => Some(error.words()),
        };
        if let Some(why) = why.as_deref().filter(|why| !why.is_empty()) {
            tell(&app, format!("[ERROR] {why}"));
        }
        log::info!("{action} {name}: {}", if why.is_none() { "done" } else { "failed" });
        why.is_none()
    };
    // Free again before the news: who hears it may ask for the next one at once.
    app.events.send(&Event::AddonDone { action, name, success });
}

fn tell(app: &App, line: String) {
    log::info!("{line:?}");
    app.events.send(&Event::AddonLog { line });
}

/// Until every screen has taken this line, and so all those before it: a command may say thousands at once.
fn tell_and_wait(app: &App, line: String) {
    let mut events = app.events.subscribe();
    tell(app, line);
    // The first event since, this line or one just before it. The bus lets go of it when all have taken it.
    let Ok(frame) = events.try_recv() else { return };
    drop(events);
    let end = Instant::now() + SLOWEST_SCREEN;
    while Arc::strong_count(&frame) > 1 && Instant::now() < end {
        thread::sleep(Duration::from_millis(1));
    }
}

/// Also when the work panics.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::mixed_attributes_style)]
    // They run a shell script.
    #![cfg(unix)]

    use std::{fs, process::Command};

    use axum::http::{Method, StatusCode};
    use futures_util::StreamExt;
    use serde_json::{Value, json};
    use tokio::{sync::broadcast::Receiver, time::timeout};
    use tokio_tungstenite::connect_async;

    use super::*;
    use crate::server::{listen, serve, testing::TestServer};

    /// Puts a shell script where the installer puts its program.
    fn stand_in(server: &TestServer, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = server.app.paths.roots().root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let text = bin.join("text");
        fs::write(&text, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&text, fs::Permissions::from_mode(0o755)).unwrap();
        // Copied by another process: a file this one had open to write may be refused as a program, when
        // another test starts a child at that moment.
        let copied = Command::new("cp").args([&text, &bin.join("gamecore-setup")]).status().unwrap();
        assert!(copied.success());
    }

    /// The lines of one operation, and whether it went well.
    async fn hear(events: &mut Receiver<std::sync::Arc<str>>) -> (Vec<String>, Value) {
        let mut lines = Vec::new();
        loop {
            let frame = timeout(Duration::from_secs(20), events.recv()).await.unwrap().unwrap();
            let mut event: Value = serde_json::from_str(&frame).unwrap();
            if event["event"] == "addon:done" {
                return (lines, event["data"].take());
            }
            lines.push(event["data"]["line"].as_str().unwrap().to_owned());
        }
    }

    // spec 01 R61
    #[tokio::test]
    async fn each_route_gives_the_command_its_word_and_the_name() {
        let server = TestServer::start();
        stand_in(&server, r#"echo "$@"; [ "$3" != unknown ]"#);
        let mut events = server.app.events.subscribe();
        for (method, path, action, name) in [
            (Method::POST, "/api/addons/roms/install", "install", "roms"),
            (Method::POST, "/api/addons/unknown/update", "update", "unknown"),
            (Method::DELETE, "/api/addons/roms", "remove", "roms"),
        ] {
            let answer = server.ask(method, path, &[], Vec::new()).await;
            assert_eq!(answer.json(), json!({"ok": true, "message": format!("{action} {name} started")}));
            let (lines, done) = hear(&mut events).await;
            assert_eq!(lines, [format!("addon {action} {name}")]);
            assert_eq!(done, json!({"action": action, "name": name, "success": name != "unknown"}));
        }
    }

    // spec 01 R62
    #[tokio::test]
    async fn the_second_of_two_is_refused_even_in_the_same_instant() {
        let server = TestServer::start();
        // Until the test says so, or for as long as a test may take.
        stand_in(
            &server,
            r#"n=0; while [ ! -e "$GAMECORE_DATA/go" ] && [ $n -lt 200 ]; do sleep 0.1; n=$((n+1)); done"#,
        );
        let mut events = server.app.events.subscribe();
        let ask = |path| server.ask(Method::POST, path, &[], Vec::new());
        let (one, two) = tokio::join!(ask("/api/addons/a/install"), ask("/api/addons/b/install"));
        assert_eq!((one.status, two.status), (StatusCode::OK, StatusCode::CONFLICT));
        assert_eq!(two.json(), json!({"detail": "another addon operation is running"}));
        assert_eq!(ask("/api/addons/b/update").await.status, StatusCode::CONFLICT);
        fs::write(server.app.paths.roots().data.join("go"), "").unwrap();
        assert_eq!(hear(&mut events).await.1["name"], "a");
        assert_eq!(ask("/api/addons/b/install").await.status, StatusCode::OK);
        assert_eq!(hear(&mut events).await.1["name"], "b");
    }

    // spec 01 R63
    #[tokio::test]
    async fn the_list_is_the_command_s_own_and_its_faults_are_told() {
        let server = TestServer::start();
        stand_in(&server, r#"[ "$*" = "addon list --json" ] && echo '{"available": [], "installed": {}}'"#);
        let list = server.get("/api/addons/available").await;
        assert_eq!(list.json(), json!({"available": [], "installed": {}}));
        for (script, why) in [("echo no network >&2; exit 1", "no network"), ("echo hello", "expected value")]
        {
            stand_in(&server, script);
            let list = server.get("/api/addons/available").await;
            assert_eq!(list.status, StatusCode::SERVICE_UNAVAILABLE);
            let detail = list.json()["detail"].as_str().unwrap().to_owned();
            assert!(detail.starts_with("gamecore-addon list failed: ") && detail.contains(why), "{detail}");
        }
    }

    #[test]
    fn the_command_knows_the_folders_of_this_pc() {
        let server = TestServer::start();
        let command = addon_command(&server.app, &["install", "rom-manager"]);
        let roots = server.app.paths.roots();
        assert_eq!(command.get_program(), roots.root.join("bin").join("gamecore-setup").as_os_str());
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["addon", "install", "rom-manager"]);
        let told = |name: &str| command.get_envs().find(|(key, _)| *key == name).unwrap().1.unwrap();
        assert_eq!(told("GAMECORE_DATA"), roots.data.as_os_str());
        assert_eq!(told("GAMECORE_BACKEND_PORT"), "8765");
    }

    #[tokio::test]
    async fn a_screen_hears_every_line_of_a_command_that_says_a_lot() {
        let server = TestServer::start();
        stand_in(&server, "seq 1 5000");
        let listener = listen(0).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(serve(listener, server.app.clone()));
        let (mut screen, _) = connect_async(format!("ws://{address}/ws")).await.unwrap();
        assert_eq!(server.post("/api/addons/roms/install", json!({})).await.status, StatusCode::OK);
        let mut lines = Vec::new();
        let done = loop {
            let said = timeout(Duration::from_secs(20), screen.next()).await.unwrap();
            let said = said.expect("the screen was thrown out").unwrap();
            let Ok(mut event) = serde_json::from_slice::<Value>(&said.into_data()) else { continue };
            match event["event"].as_str() {
                Some("addon:log") => lines.push(event["data"]["line"].as_str().unwrap().to_owned()),
                Some("addon:done") => break event["data"].take(),
                _ => {}
            }
        };
        assert_eq!(done["success"], true);
        assert_eq!(lines, (1..=5000).map(|number| number.to_string()).collect::<Vec<_>>());
    }
}
