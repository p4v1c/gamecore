//! GameCore as a program somebody opens on their desktop: nothing of it runs before, and nothing after.

use std::{
    env,
    fs::{File, TryLockError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use ureq::Agent;

use super::{
    installed,
    runtime::{BLUETOOTH, CLOSING, Runtime, log, root_is_at_work},
    signals::Signals,
    user_units::{INTERFACE, TARGET, Units},
};
use crate::{
    linux::{pc::Pc, web_front},
    server::Server,
};

const SERVER: &str = "gamecore-backend.service";
const PAUSE: Duration = Duration::from_secs(2);
/// For one that is being closed.
const CLOSES_WITHIN: Duration = Duration::from_secs(60);
const QUESTION: Duration = Duration::from_secs(5);
/// The slowest game that writes its save.
const GAMES: Duration = Duration::from_secs(60);

struct Application {
    units: Units,
    runtime: Runtime,
    port: u16,
}

/// Who closes: the program that opened GameCore holds it until all has stopped.
struct Held(File);

impl Drop for Held {
    /// Closing the file is not enough: a program started at this instant holds a copy of it.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub fn open(pc: &Pc) -> Result<()> {
    let opened = installed::find().and_then(|installed| {
        if installed.is_console {
            // From the desktop of a console: back to the session that has none.
            let words = ["-n", "/usr/lib/gamecore/gamecore-session", "select", "gamecore", "--restart-dm"];
            return pc.must("sudo", &words).map(drop);
        }
        Application::here(pc, installed.port)?.open()
    });
    if let Err(error) = &opened {
        // Started by an icon: there is no terminal to read.
        let _ = pc.ask("notify-send", &["--app-name=GameCore", "--", "GameCore", &format!("{error:#}")]);
    }
    opened
}

/// Closes the one that is open, whoever opened it.
pub fn close(pc: &Pc) -> Result<()> {
    let installed = installed::find()?;
    if installed.is_console {
        bail!("GameCore is what this PC shows: its own menu opens the desktop");
    }
    let application = Application::here(pc, installed.port)?;
    application.runtime.put(CLOSING)?;
    // Held until all has stopped: a GameCore opened now waits for it.
    let mut held = application.hold(Duration::ZERO)?;
    if held.is_none() {
        // It sees its interface go, and closes the rest itself.
        application.units.tell(&["stop", TARGET, INTERFACE])?;
        held = application.hold(CLOSES_WITHIN * 2)?;
        if held.is_some() {
            return Ok(());
        }
        log("the program that opened GameCore does not close it");
    }
    application.close();
    drop(held);
    Ok(())
}

/// After the hook of an addon, which starts its unit for every sign-in. Spec 11 R77.
pub fn adopt(pc: &Pc) -> Result<()> {
    if installed::find()?.is_console {
        return Ok(());
    }
    let units = Units::of_this_account(pc)?;
    units.belong_to_the_session(true)?;
    let ours = units.of_the_session()?;
    if ours.is_empty() || units.interface_is_open() {
        return Ok(());
    }
    let mut words = vec!["stop"];
    words.extend(ours.iter().map(String::as_str));
    units.tell(&words)
}

impl Application {
    fn here(pc: &Pc, port: u16) -> Result<Self> {
        Ok(Self { units: Units::of_this_account(pc)?, runtime: Runtime::open()?, port })
    }

    /// `None`: another process has it, also after this time.
    fn hold(&self, limit: Duration) -> Result<Option<Held>> {
        let file = File::create(self.runtime.path("app.lock")).context("app.lock")?;
        let end = Instant::now() + limit;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Held(file))),
                Err(TryLockError::WouldBlock) if Instant::now() < end => {
                    thread::sleep(Duration::from_millis(200));
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error).context("app.lock"),
            }
        }
    }

    fn open(&self) -> Result<()> {
        let display =
            env::var("DISPLAY").context("GameCore needs a desktop with X11, or XWayland, to open")?;
        // spec 11 R73
        let _held = match self.hold(Duration::ZERO)? {
            Some(held) => held,
            None if !self.runtime.has(CLOSING) => {
                platform::real().game_windows.raise_interface()?;
                return Ok(());
            }
            None => self.hold(CLOSES_WITHIN)?.context("GameCore is still closing. Try again in a moment.")?,
        };
        self.runtime.take(CLOSING);
        self.refuse_a_stranger()?;
        let signals = Signals::listen()?;
        self.runtime.declare(&display, env::var("XAUTHORITY").ok().as_deref(), None)?;
        let opened = self.start(env::var_os("XAUTHORITY").is_some());
        if opened.is_ok() {
            log("GameCore is open");
            self.stay(|| signals.wait(PAUSE));
        }
        self.close();
        opened
    }

    // spec 11 R74
    /// It would start again for ever, behind an interface that waits for it.
    fn refuse_a_stranger(&self) -> Result<()> {
        if !self.units.pc.runs(SERVER) && Server::new(self.port).is_listening() {
            bail!(
                "Another program uses port {}, which GameCore needs. Close it, then open GameCore again.",
                self.port
            );
        }
        Ok(())
    }

    /// The interface first: it covers the time the server takes.
    fn start(&self, has_cookie: bool) -> Result<()> {
        let names = ["import-environment", "DISPLAY", "XAUTHORITY"];
        self.units.tell(names.get(..if has_cookie { 3 } else { 2 }).unwrap_or(&names))?;
        self.units.belong_to_the_session(true)?;
        let _ = self.units.tell(&["reset-failed", INTERFACE]);
        self.units.tell(&["start", TARGET])?;
        self.as_root("start", SERVER)
            .context("GameCore could not start its server. Run the installer again")?;
        // The site of somebody else is not ours to start.
        if web_front::is_ours(&self.units.pc)
            && let Err(error) = self.as_root("start", "caddy.service")
        {
            log(&format!("no web page: {error:#}"));
        }
        if !self.units.pc.runs("bluetooth.service") {
            match self.as_root("start", "bluetooth.service") {
                Ok(()) => self.runtime.put(BLUETOOTH)?,
                Err(error) => log(&format!("no Bluetooth: {error:#}")),
            }
        }
        Ok(())
    }

    /// Until the interface has ended, or somebody signs out.
    fn stay(&self, is_told_to_end: impl Fn() -> bool) {
        let mut was_missing = false;
        while !is_told_to_end() {
            let is_missing = !self.units.interface_is_open() && !root_is_at_work();
            if is_missing && was_missing {
                return;
            }
            was_missing = is_missing;
        }
    }

    // spec 11 R70
    /// Every part is tried, whatever the one before answered.
    fn close(&self) {
        let told = |what: Result<()>| {
            if let Err(error) = what {
                log(&format!("{error:#}"));
            }
        };
        told(self.runtime.put(CLOSING));
        // With its target, or an update that ends now would open it again.
        told(self.units.tell(&["stop", TARGET, INTERFACE]));
        // An update runs inside the server.
        while root_is_at_work() || self.asks("/api/update/status").get("running") == Some(&true.into()) {
            thread::sleep(PAUSE);
        }
        // While the server is there: a game has its own unit, and stays without it.
        told(self.end_games());
        told(self.units.belong_to_the_session(true));
        match self.units.of_the_session() {
            Ok(units) if !units.is_empty() => {
                let mut words = vec!["stop"];
                words.extend(units.iter().map(String::as_str));
                told(self.units.tell(&words));
            }
            units => told(units.map(drop)),
        }
        // While the screen is declared: the server gives its settings back.
        told(self.as_root("stop", SERVER));
        if web_front::is_ours(&self.units.pc) {
            told(self.as_root("stop", "caddy.service"));
        }
        if self.runtime.take(BLUETOOTH) {
            told(self.as_root("stop", "bluetooth.service"));
        }
        self.runtime.withdraw();
        self.runtime.take(CLOSING);
        log("GameCore is closed");
    }

    /// `systemctl <verb> <unit>` of the system, a line sudo knows word for word.
    fn as_root(&self, verb: &str, unit: &str) -> Result<()> {
        self.units.pc.must("sudo", &["-n", "/usr/bin/systemctl", verb, unit]).map(drop)
    }

    fn agent(limit: Duration) -> Agent {
        Agent::config_builder().proxy(None).max_redirects(0).timeout_global(Some(limit)).build().into()
    }

    /// `null`: no answer.
    fn asks(&self, path: &str) -> Value {
        let answer = Self::agent(QUESTION).get(format!("http://127.0.0.1:{}{path}", self.port)).call();
        answer.ok().and_then(|mut answer| answer.body_mut().read_json().ok()).unwrap_or_default()
    }

    fn end_games(&self) -> Result<()> {
        if !Server::new(self.port).is_listening() {
            return Ok(());
        }
        let address = format!("http://127.0.0.1:{}/api/power/close-games", self.port);
        let answer = Self::agent(GAMES).post(address).send_json(json!({"leaving": true}));
        answer.map(drop).context("the games were not all closed")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, mpsc},
    };

    use tempfile::TempDir;

    use super::*;
    use crate::{
        fake::FakeSystem,
        linux::{testing, written::write},
        system::SystemSetup,
    };

    fn application() -> (TempDir, Application, Arc<FakeSystem>) {
        let (folder, pc, fake) = testing::pc();
        let units = Units { pc, folder: folder.path().join("units") };
        let runtime = Runtime::at(folder.path()).unwrap();
        let port = fake.port();
        (folder, Application { units, runtime, port }, fake)
    }

    // spec 11 R70
    #[test]
    fn closing_stops_what_opening_started_and_nothing_else() {
        let (_folder, application, fake) = application();
        let site = application.units.pc.file("/etc/caddy/Caddyfile");
        write(&site, b"my.site", 0o644).unwrap();
        // On already: not ours to switch off.
        application.start(true).unwrap();
        application.close();
        let asked = fake.asked().join("\n");
        assert!(!asked.contains("caddy") && !asked.contains("stop bluetooth"));
        assert!(asked.find("start gamecore-session.target") < asked.find("start gamecore-backend"));

        write(&site, b"# GameCore", 0o644).unwrap();
        fake.behave(|pc| pc.failing.push("is-active --quiet bluetooth".into()));
        application.start(false).unwrap();
        fake.asked();
        std::fs::create_dir_all(application.units.folder.join("gamecore-session.target.wants")).unwrap();
        std::fs::write(application.units.folder.join("gamecore-session.target.wants/embertv.service"), "")
            .unwrap();
        application.close();
        let asked = fake.asked();
        assert_eq!(
            asked,
            [
                "/usr/bin/systemctl --user stop gamecore-session.target gamecore-ui.service",
                "/usr/bin/systemctl --user stop embertv.service",
                "/usr/bin/sudo -n /usr/bin/systemctl stop gamecore-backend.service",
                "/usr/bin/sudo -n /usr/bin/systemctl stop caddy.service",
                "/usr/bin/sudo -n /usr/bin/systemctl stop bluetooth.service",
            ]
        );
        assert!(!application.runtime.has(CLOSING) && !application.runtime.has(BLUETOOTH));
    }

    // spec 11 R71
    #[test]
    fn an_update_that_runs_is_waited_for_before_anything_is_stopped() {
        let (_folder, application, fake) = application();
        let server = TcpListener::bind(("127.0.0.1", application.port)).unwrap();
        let pc = fake.clone();
        // What had been asked at each question about the update, which runs at the first one.
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            let mut runs = true;
            for client in server.incoming() {
                let (mut client, mut request) = (client.unwrap(), [0; 2048]);
                let read = client.read(&mut request).unwrap();
                let mut body = "{}".to_owned();
                if String::from_utf8_lossy(&request[..read]).contains("/api/update/status") {
                    body = json!({"running": runs}).to_string();
                    runs = false;
                    tell.send(pc.asked()).unwrap();
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
                let _ = write!(client, "{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        });
        application.close();
        let before: Vec<_> = told.try_iter().collect();
        assert_eq!(before.len(), 2);
        assert!(!before.concat().iter().any(|line| line.contains("stop gamecore-backend")));
        assert!(fake.asked().iter().any(|line| line.contains("stop gamecore-backend")));
    }

    // spec 11 R73
    #[test]
    fn a_second_one_finds_it_open() {
        let (_folder, application, _) = application();
        let held = application.hold(Duration::ZERO).unwrap().unwrap();
        assert!(application.hold(Duration::from_millis(300)).unwrap().is_none());
        drop(held);
        assert!(application.hold(Duration::ZERO).unwrap().is_some());
    }

    // spec 11 R74
    #[test]
    fn a_stranger_on_the_port_is_named_and_our_own_server_is_none() {
        let (_folder, application, fake) = application();
        fake.start_all(&fake.root()).unwrap();
        application.refuse_a_stranger().unwrap();
        fake.behave(|pc| pc.failing.push("is-active --quiet gamecore-backend".into()));
        let refused = application.refuse_a_stranger().unwrap_err().to_string();
        assert!(refused.contains(&format!("port {}", fake.port())), "{refused}");
    }

    // spec 11 R75
    #[test]
    fn an_interface_that_starts_again_is_not_a_closed_one() {
        let (_folder, application, fake) = application();
        let asked = Cell::new(0);
        let states = ["active", "activating", "inactive", "active", "failed", "failed", "active"];
        application.stay(|| {
            let state = states[asked.get()];
            fake.behave(|pc| pc.answers = vec![("is-active gamecore-ui".into(), state.into())]);
            asked.set(asked.get() + 1);
            false
        });
        assert_eq!(asked.get(), 6);
        application.stay(|| true);
    }
}
