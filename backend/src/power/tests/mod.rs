//! The whole feature on a fake PC.

mod going;
mod resting;
mod standing_by;
mod timers;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use platform::{Os, roots::Roots};
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

use super::{lock, stages::Stage, standby};
use crate::{App, foundation::config::Config, server::testing::TestServer};

const PATIENCE: Duration = Duration::from_secs(10);
/// Long enough for something that must not happen.
const QUIET: Duration = Duration::from_millis(150);

struct Console {
    server: TestServer,
    events: Receiver<Arc<str>>,
}

impl Console {
    fn on(system: Os) -> Self {
        let server = TestServer::on(system);
        // A picture at once.
        set_file(&server.app, "standby.json", &json!({"wake_settle_secs": 0}));
        let events = server.app.events.subscribe();
        Self { server, events }
    }

    /// One that hears the PC sleep and wake, and sleeps as `kind` says.
    async fn listening(system: Os, kind: &str) -> Self {
        let console = Self::on(system);
        console.happen("sleep-kind", json!({"kind": kind}));
        // Said once somebody listens, which nothing else shows.
        tokio::spawn(super::sleep::follow(console.app().clone()));
        tokio::time::sleep(QUIET).await;
        console
    }

    fn app(&self) -> &App {
        &self.server.app
    }

    fn happen(&self, event: &str, body: Value) {
        self.server.pc().happen(event, &body).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        self.server.pc().calls()
    }

    fn count(&self, call: &str) -> usize {
        self.calls().iter().filter(|known| *known == call).count()
    }

    async fn wait_for_call(&self, call: &str, times: usize) {
        wait_until(call, || self.count(call) >= times).await;
    }

    async fn wait_for_event(&mut self, name: &str) -> Value {
        let find = async {
            loop {
                let message: Value = serde_json::from_str(&self.events.recv().await.unwrap()).unwrap();
                if message["event"] == name {
                    return message["data"].clone();
                }
            }
        };
        tokio::time::timeout(PATIENCE, find).await.unwrap_or_else(|_| panic!("no {name}"))
    }

    /// Those not read yet.
    fn events_so_far(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.events.try_recv().ok())
            .map(|message| {
                serde_json::from_str::<Value>(&message).unwrap()["event"].as_str().unwrap().to_owned()
            })
            .collect()
    }

    fn stage(&self) -> Stage {
        standby::stage(self.app())
    }

    /// As if nobody had touched it for so long.
    fn leave_alone(&self, minutes: u64) {
        let ago = Instant::now().checked_sub(Duration::from_secs(minutes * 60)).unwrap();
        lock(&self.app().power.stages).touch(ago);
    }

    /// Starts an application of the grid.
    async fn open(&self) -> crate::server::testing::TestAnswer {
        let grid =
            json!([{"id": "tv", "kind": "app", "type": "application", "label": "TV", "path": "/bin/tv"}]);
        set_file(self.app(), "apps.json", &grid);
        self.server.post("/api/games/launch", json!({"system_id": "tv"})).await
    }

    async fn state(&self) -> Value {
        self.server.get("/api/power/state").await.json()
    }

    fn file(&self, name: &str) -> Option<Value> {
        file(self.app(), name)
    }
}

/// The same PC with GameCore as one program of its desktop.
fn application(system: Os, folder: &tempfile::TempDir) -> App {
    let place = |name: &str| folder.path().join(name);
    let roots =
        Roots { root: place("program"), data: place("data"), state: place("state"), home: place("home") };
    std::fs::create_dir(&roots.data).unwrap();
    let machine = platform::fake(&roots.data, system);
    let config = |name: &str| (name == "GAMECORE_CONSOLE_MODE").then(|| "0".to_owned());
    let app = App::new(roots, Config::from(config, "v1.2.3"), machine);
    app.paths.create_folders().unwrap();
    app
}

fn file(app: &App, name: &str) -> Option<Value> {
    let bytes = std::fs::read(app.paths.config_file(name)).ok()?;
    Some(serde_json::from_slice(&bytes).unwrap())
}

fn set_file(app: &App, name: &str, value: &Value) {
    std::fs::write(app.paths.config_file(name), value.to_string()).unwrap();
}

async fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < end, "never: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
