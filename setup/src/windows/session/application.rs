//! GameCore as an application: what starts with it, and ends with it. Nothing of it runs before the shortcut is
//! opened, nor after it is closed.

use std::{
    net::{Ipv4Addr, TcpListener},
    process::ExitCode,
    time::{Duration, Instant},
};

use anyhow::Result;
use serde_json::json;
use ureq::Agent;

use super::{
    POLL,
    desktop_trip::{Real, open_the_desktop},
    environment::Environment,
    programs,
    supervisor::Supervisor,
};
use crate::windows::{
    addon_tasks, running,
    steps::caddy,
    win32::{screen, services, signals::Signal},
};

/// A game gets up to 25 s to close and to save.
const CLOSE_GAMES: Duration = Duration::from_secs(30);
const COME_FORWARD: Duration = Duration::from_secs(10);
const READABLE: Duration = Duration::from_secs(30);

fn agent(limit: Duration) -> Agent {
    let config = Agent::config_builder().http_status_as_error(false).proxy(None).max_redirects(0);
    config.timeout_global(Some(limit)).build().into()
}

fn ask(port: u16, path: &str, body: &serde_json::Value, limit: Duration) {
    if let Err(error) = agent(limit).post(format!("http://127.0.0.1:{port}{path}")).send_json(body) {
        log::warn!("{path}: {error}");
    }
}

/// Also one that is still starting, which says 503.
fn is_gamecore(port: u16) -> bool {
    let asked = agent(Duration::from_secs(3)).get(format!("http://127.0.0.1:{port}/api/ready")).call();
    let Ok(mut answer) = asked else { return false };
    let body: Option<serde_json::Value> = answer.body_mut().read_json().ok();
    answer.status() == 503 || body.is_some_and(|body| body.get("ready").is_some())
}

/// By another program. A server that outlived its session is ours.
fn is_taken_by_another(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() && !is_gamecore(port)
}

/// What the loop below needs of the PC.
struct Around<'a> {
    /// Waits for that long at most. Whether the shortcut was opened.
    is_opened: &'a dyn Fn(Duration) -> bool,
    supervisor: &'a dyn Fn() -> Supervisor<'a>,
    open: &'a dyn Fn(),
    come_forward: &'a dyn Fn(),
    close: &'a dyn Fn(Option<u32>),
}

/// Until the player closes it. Opened again while it closes, it starts again.
fn serve(around: &Around) {
    loop {
        let mut supervisor = (around.supervisor)();
        (around.open)();
        while !supervisor.is_left() {
            if (around.is_opened)(POLL) {
                supervisor.show(Instant::now());
                (around.come_forward)();
            }
            supervisor.tick(Instant::now());
        }
        (around.close)(supervisor.server_pid());
        if !(around.is_opened)(Duration::ZERO) {
            return;
        }
    }
}

pub fn run(environment: &Environment, show: &Signal) -> Result<ExitCode> {
    let port = environment.port;
    if is_taken_by_another(port) {
        let text = format!(
            "Another program uses port {port}, which GameCore needs. Close it, then open GameCore again."
        );
        log::error!("{text}");
        screen::say(&text, READABLE);
        return Ok(ExitCode::FAILURE);
    }
    if let Err(error) = open_the_desktop(&Real) {
        log::error!("no desktop: {error:#}");
    }
    serve(&Around {
        is_opened: &|limit| show.heard(limit),
        supervisor: &|| {
            programs::log_when_ready(port);
            programs::supervisor(environment)
        },
        open: &|| {
            say_if_failed(services::start(caddy::SERVICE).map(drop));
            say_if_failed(addon_tasks::start());
        },
        come_forward: &|| ask(port, "/api/games/interface", &json!({}), COME_FORWARD),
        close: &|server| {
            // No game starts any more after this one.
            ask(port, "/api/power/close-games", &json!({ "leaving": true }), CLOSE_GAMES);
            if let Some(pid) = server {
                running::end_tree(pid);
            }
            say_if_failed(addon_tasks::stop());
            say_if_failed(caddy::stop());
            log::info!("GameCore was closed, with all it started");
        },
    });
    Ok(ExitCode::SUCCESS)
}

fn say_if_failed(done: Result<()>) {
    if let Err(error) = done {
        log::warn!("{error:#}");
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        io::{Read, Write},
        thread,
    };

    use super::*;
    use crate::windows::session::supervisor::{Part, Program};

    struct Fake(u32);

    impl Program for Fake {
        fn exit_code(&self) -> Option<u32> {
            // The interface is left at once, the server runs.
            (self.0 == 1).then_some(0)
        }

        fn end(&self) {}

        fn pid(&self) -> u32 {
            self.0
        }
    }

    // spec 11 R73
    #[test]
    fn opened_while_it_closes_it_starts_again() {
        let said = RefCell::new(Vec::new());
        let say = |what: &str| said.borrow_mut().push(what.to_owned());
        let left = RefCell::new(vec![true, false]);
        serve(&Around {
            is_opened: &|limit| limit.is_zero() && left.borrow_mut().remove(0),
            supervisor: &|| {
                say("start");
                let start = |part| -> Result<Box<dyn Program>> {
                    Ok(Box::new(Fake(if part == Part::Interface { 1 } else { 42 })))
                };
                Supervisor::new(Instant::now(), Box::new(start), Box::new(|| true))
            },
            open: &|| say("open"),
            come_forward: &|| say("forward"),
            close: &|server| say(&format!("close {server:?}")),
        });
        let once = ["start", "open", "close Some(42)"];
        assert_eq!(*said.borrow(), [once, once].concat());
    }

    /// Answers every question with this until the test ends.
    fn stranger(answer: &'static str) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut stream in listener.incoming().map_while(std::result::Result::ok) {
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        port
    }

    // spec 11 R74
    #[test]
    fn a_port_held_by_a_stranger_is_told_from_our_own_server() {
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n{\"ready\":true}";
        let starting = "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let other = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi";
        assert!(!is_taken_by_another(stranger(ok)));
        assert!(!is_taken_by_another(stranger(starting)));
        assert!(is_taken_by_another(stranger(other)));
        assert!(is_taken_by_another(stranger("SSH-2.0-x\r\n")));
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        assert!(!is_taken_by_another(free));
    }
}
