//! The order in which the server starts and stops. Spec 01 §1.1.

use std::{
    process::ExitCode,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use platform::{
    Machine,
    roots::Roots,
    supervisor::{self, Notice},
};
use serde_json::{Map, Value, json};
use tokio::task::JoinSet;

use crate::{
    App, emulators,
    foundation::{Error, Event, config::Config, errors::Result, logs, worker::BLOCKING_THREADS},
    launch, power, profiles, server,
};

/// An old disk may first have to spin up.
const OPEN_DATABASE: Duration = Duration::from_secs(60);
/// A repair reads the folder of every console.
const REPAIR: Duration = Duration::from_secs(600);
/// What a stop may take in all, the games left alone.
const STOP: Duration = Duration::from_secs(3);
/// A third of `WatchdogSec`.
const WATCHDOG: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Database,
    Session,
    PlaytimeRepair,
    Screen,
    Power,
}

const STEPS: [(Step, &str); 5] = [
    (Step::Database, "database"),
    (Step::Session, "session"),
    (Step::PlaytimeRepair, "playtime_repair"),
    (Step::Screen, "screen"),
    (Step::Power, "power"),
];

/// Where the start is. Read ten times a second by the shell: one lock, no file, no process.
pub struct Steps {
    since: Instant,
    /// `true` done, `false` failed, absent pending.
    ended: Mutex<Vec<(Step, bool)>>,
}

impl Default for Steps {
    fn default() -> Self {
        Self { since: Instant::now(), ended: Mutex::default() }
    }
}

impl Steps {
    pub fn end(&self, step: Step, is_done: bool) {
        self.ended.lock().unwrap_or_else(PoisonError::into_inner).push((step, is_done));
    }

    /// Whether the interface may ask its questions, and the body of `/api/ready`.
    pub fn report(&self) -> (bool, Value) {
        let ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let state = |step| ended.iter().rev().find(|(known, _)| *known == step).map(|(_, is_done)| *is_done);
        // Nothing else is worth keeping the screen black for.
        let is_ready = [Step::Database, Step::Session].into_iter().all(|step| state(step) == Some(true));
        let steps: Map<String, Value> = STEPS
            .into_iter()
            .map(|(step, name)| {
                let word = match state(step) {
                    None => "pending",
                    Some(true) => "done",
                    Some(false) => "failed",
                };
                (name.to_owned(), word.into())
            })
            .collect();
        let since = (self.since.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
        let state = if is_ready { "ready" } else { "starting" };
        (is_ready, json!({"ready": is_ready, "state": state, "steps": steps, "since_start_s": since}))
    }
}

/// `gamecore serve`.
pub fn serve() -> ExitCode {
    let roots = Roots::find();
    let config = Config::read(&roots.root);
    let machine = match choose_machine(&roots) {
        Ok(machine) => machine,
        Err(sentence) => {
            eprintln!("gamecore: {sentence}");
            return ExitCode::from(2);
        }
    };
    let app = App::new(roots, config, machine);
    // An unplugged disk: the supervisor starts the server again until it is back.
    if let Err(error) = app.paths.create_folders() {
        eprintln!("gamecore: the player's folder {}: {error}", app.paths.roots().data.display());
        return ExitCode::FAILURE;
    }
    logs::install(&app.paths.logs(), app.config.is_debug);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(BLOCKING_THREADS)
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            log::error!("no threads: {error}");
            return ExitCode::FAILURE;
        }
    };
    let ended = runtime.block_on(run(app));
    // A worker that hangs must not keep the server from ending; one that writes gets its time.
    runtime.shutdown_timeout(STOP);
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("the server stops: {}", error.words());
            ExitCode::FAILURE
        }
    }
}

/// `GAMECORE_FAKE=linux` or `windows` gives a PC that touches nothing. A release does not know the word.
#[cfg(feature = "fake")]
fn choose_machine(roots: &Roots) -> std::result::Result<Machine, String> {
    match std::env::var("GAMECORE_FAKE").as_deref() {
        Ok("linux") => Ok(platform::fake(&roots.data, platform::Os::Linux)),
        Ok("windows") => Ok(platform::fake(&roots.data, platform::Os::Windows)),
        Ok("") | Err(_) => Ok(platform::real()),
        Ok(other) => Err(format!("GAMECORE_FAKE is linux or windows, not {other}")),
    }
}

#[cfg(not(feature = "fake"))]
fn choose_machine(_roots: &Roots) -> std::result::Result<Machine, String> {
    Ok(platform::real())
}

async fn run(app: App) -> Result<()> {
    prepare(&app).await?;
    let listener = server::listen(app.config.port).await?;
    log::warn!("GameCore {} answers on port {}", app.config.version, app.config.port);
    let mut running = JoinSet::new();
    running.spawn(server::serve(listener, app.clone()));
    supervisor::tell(Notice::Ready);

    let watchers = tokio::spawn(watch(app.clone()));
    tokio::select! {
        asked = supervisor::stop_requested() => asked?,
        () = app.stopping.cancelled() => {}
        // Only a fault of the listener ends it.
        ended = running.join_next() => {
            app.stopping.cancel();
            if let Some(Ok(Err(error))) = ended {
                return Err(error.into());
            }
        }
    }
    supervisor::tell(Notice::Stopping);
    app.stopping.cancel();
    let tidy = async {
        power::give_back(&app).await;
        let _ = watchers.await;
        while running.join_next().await.is_some() {}
    };
    if tokio::time::timeout(STOP, tidy).await.is_err() {
        log::warn!("the stop took longer than {STOP:?}");
    }
    Ok(())
}

/// What must be known before anybody is answered.
///
/// Until the port opens a client is refused, which it understands. Were it open earlier, it would be told
/// that nothing runs over a game that does.
pub async fn prepare(app: &App) -> Result<()> {
    let of_worker = app.clone();
    let opened = app.workers.run("database", OPEN_DATABASE, move || of_worker.db.open()).await;
    app.boot.end(Step::Database, opened.is_ok());
    opened?;

    log_failure("finding the games left running", launch::adopt(app).await);
    // Done even then: the question was asked.
    app.boot.end(Step::Session, true);
    log_failure("giving back the saves left placed", profiles::release_leftovers(app).await);
    Ok(())
}

/// Everything nobody waits for.
pub async fn watch(app: App) {
    let once = async {
        tokio::join!(repair_installs(&app), repair_playtime(&app), settle_power(&app));
    };
    let alive = async {
        loop {
            supervisor::tell(Notice::Alive);
            tokio::time::sleep(WATCHDOG).await;
        }
    };
    tokio::select! {
        () = app.stopping.cancelled() => {}
        () = async { tokio::join!(once, server::run_tasks(&app)); } => {}
        () = alive => {}
    }
}

async fn repair_installs(app: &App) {
    let of_worker = app.clone();
    let repaired = app.workers.run("installs", REPAIR, move || emulators::recover(&of_worker)).await;
    log_failure("repairing an interrupted install", repaired);
}

async fn repair_playtime(app: &App) {
    let of_worker = app.clone();
    let moved = app.workers.run("playtime", REPAIR, move || profiles::repair_playtime(&of_worker)).await;
    app.boot.end(Step::PlaytimeRepair, moved.is_ok());
    if let Ok(moved @ 1..) = moved {
        app.events.send(&Event::PlaytimeRekeyed { moved });
    }
    log_failure("repairing the play time", moved);
}

async fn settle_power(app: &App) {
    let lit = power::light_screen(app).await;
    app.boot.end(Step::Screen, lit.is_ok());
    log_failure("lighting the screen", lit);
    let settled = power::settle(app).await;
    app.boot.end(Step::Power, settled.is_ok());
    log_failure("taking the screen timers", settled);
}

fn log_failure<T>(what: &str, answer: Result<T>) {
    if let Err(error) = answer {
        match error {
            Error::Refused { detail, .. } => log::warn!("{what}: {detail}"),
            Error::Failed(cause) => log::error!("{what}: {cause:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 01 R38, R39
    #[test]
    fn only_the_database_and_the_session_are_waited_for() {
        let steps = Steps::default();
        assert_eq!(steps.report().1["state"], "starting");
        steps.end(Step::Database, true);
        assert!(!steps.report().0);
        steps.end(Step::Session, true);
        let (is_ready, body) = steps.report();
        assert!(is_ready);
        assert_eq!(body["steps"]["session"], "done");
        assert_eq!(body["steps"]["screen"], "pending");
        steps.end(Step::Screen, false);
        assert_eq!(steps.report().1["steps"]["screen"], "failed");
        assert!(steps.report().0);
    }

    // spec 01 R38
    #[test]
    fn a_failed_database_is_never_ready() {
        let steps = Steps::default();
        steps.end(Step::Session, true);
        steps.end(Step::Database, false);
        assert!(!steps.report().0);
    }
}
