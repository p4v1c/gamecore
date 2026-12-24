//! The order in which the server starts and stops. Spec 01 §1.1.

use std::{
    io,
    process::ExitCode,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use platform::{
    Machine, files,
    roots::Roots,
    supervisor::{self, Notice},
};
use serde_json::{Map, Value, json};
use tokio::{
    runtime::Runtime,
    task::{JoinHandle, JoinSet},
};

use crate::{
    App, emulators,
    foundation::{Error, Event, config::Config, errors::Result, logs, worker::BLOCKING_THREADS},
    launch, power, profiles, server,
};

/// An old disk may first have to spin up.
const OPEN_DATABASE: Duration = Duration::from_secs(60);
/// A repair reads the folder of every console.
const REPAIR: Duration = Duration::from_secs(600);
/// What a stop may take in all, workers included and the games left alone.
const STOP: Duration = Duration::from_secs(3);
/// How often the TV is looked for until a session shows something on it.
const DISPLAY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 2 });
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
    let ended = runtime.block_on(run(&app));
    let code = if ended.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    stop(runtime, &app, ended);
    log::logger().flush();
    code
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

struct Running {
    server: JoinSet<io::Result<()>>,
    watchers: JoinHandle<()>,
}

/// Until somebody asks for the end.
async fn run(app: &App) -> Result<Running> {
    prepare(app).await?;
    let listener = server::listen(app.config.port).await?;
    log::info!("GameCore {} answers on port {}", app.config.version, app.config.port);
    let mut server = JoinSet::new();
    server.spawn(server::serve(listener, app.clone()));
    supervisor::tell(Notice::Ready);

    let watchers = tokio::spawn(watch(app.clone()));
    tokio::select! {
        asked = supervisor::stop_requested() => asked?,
        () = app.stopping.cancelled() => {}
        // Only a fault of the listener ends it.
        ended = server.join_next() => {
            if let Some(Ok(Err(error))) = ended {
                return Err(error.into());
            }
        }
    }
    Ok(Running { server, watchers })
}

fn stop(runtime: Runtime, app: &App, ended: Result<Running>) {
    let end = Instant::now() + STOP;
    supervisor::tell(Notice::Stopping);
    app.stopping.cancel();
    match ended {
        Ok(running) => runtime.block_on(tidy(app, running)),
        Err(error) => log::error!("the server stops: {}", error.words()),
    }
    // A worker that hangs must not keep the server from ending; one that writes gets what is left.
    runtime.shutdown_timeout(end.saturating_duration_since(Instant::now()));
}

async fn tidy(app: &App, mut running: Running) {
    let all = async {
        attempt(app, "giving the screen timers back", |app| async move {
            power::give_back(&app).await;
            Ok(())
        })
        .await;
        let _ = running.watchers.await;
        while running.server.join_next().await.is_some() {}
    };
    if tokio::time::timeout(STOP, all).await.is_err() {
        log::warn!("the stop took longer than {STOP:?}");
    }
}

/// Does one step of the start or of the stop. A refusal or a panic in it is logged and costs that step only.
/// Spec 01 §1.1.
async fn attempt<T, F, Fut>(app: &App, what: &str, step: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(App) -> Fut,
    Fut: Future<Output = Result<T>> + Send + 'static,
{
    // A set, so that dropping this ends the step too.
    let mut alone = JoinSet::new();
    alone.spawn(step(app.clone()));
    let answer = match alone.join_next().await? {
        Ok(answer) => answer,
        Err(fault) => Err(fault.into()),
    };
    match answer {
        Ok(answer) => return Some(answer),
        Err(Error::Refused { detail, .. }) => log::warn!("{what}: {detail}"),
        Err(Error::Failed(cause)) => log::error!("{what}: {cause:#}"),
    }
    None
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

    attempt(app, "finding the games left running", |app| async move { launch::adopt(&app).await }).await;
    // Done even then: the question was asked.
    app.boot.end(Step::Session, true);
    let release = |app| async move { profiles::release_leftovers(&app).await };
    attempt(app, "giving back the saves left placed", release).await;
    Ok(())
}

/// Everything nobody waits for.
pub async fn watch(app: App) {
    let once = async {
        tokio::join!(repair_installs(&app), repair_playtime(&app), settle_power(&app), sweep(&app));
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
    attempt(app, "repairing an interrupted install", |app| async move {
        let of_worker = app.clone();
        app.workers.run("installs", REPAIR, move || emulators::recover(&of_worker)).await
    })
    .await;
}

async fn repair_playtime(app: &App) {
    let moved = attempt(app, "repairing the play time", |app| async move {
        let of_worker = app.clone();
        app.workers.run("playtime", REPAIR, move || profiles::repair_playtime(&of_worker)).await
    })
    .await;
    app.boot.end(Step::PlaytimeRepair, moved.is_some());
    if let Some(moved @ 1..) = moved {
        app.events.send(&Event::PlaytimeRekeyed { moved });
    }
}

async fn settle_power(app: &App) {
    // The server is there before the session of the TV, which may even wait for a password.
    let light = |app: App| async move { once_there_is_a_display(|| power::light_screen(&app)).await };
    let lit = attempt(app, "lighting the screen", light).await;
    app.boot.end(Step::Screen, lit.is_some());
    let settle = |app: App| async move { once_there_is_a_display(|| power::settle(&app)).await };
    let settled = attempt(app, "taking the screen timers", settle).await;
    app.boot.end(Step::Power, settled.is_some());
}

async fn once_there_is_a_display<Fut: Future<Output = Result<()>>>(step: impl Fn() -> Fut) -> Result<()> {
    loop {
        match step().await {
            Err(Error::Failed(cause)) if cause.downcast_ref() == Some(&platform::Error::NoDisplay) => {
                tokio::time::sleep(DISPLAY).await;
            }
            answer => return answer,
        }
    }
}

/// What a power cut left of the settings being written.
async fn sweep(app: &App) {
    attempt(app, "removing unfinished files", |app| async move {
        let folder = app.paths.config();
        app.workers.run("files", REPAIR, move || files::remove_leftovers(&folder)).await
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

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

    // spec 01 §1.1
    #[tokio::test]
    async fn a_step_that_panics_costs_that_step_only() {
        let server = TestServer::start();
        let falls = |_| async { if true { panic!("a fault in a feature") } else { Ok(()) } };
        let holds = |_| async { Ok(7) };
        let (fallen, held) =
            tokio::join!(attempt(&server.app, "falls", falls), attempt(&server.app, "holds", holds));
        assert_eq!((fallen, held), (None, Some(7)));
    }

    #[tokio::test]
    async fn a_screen_without_a_session_is_waited_for_and_no_fault() {
        let asked = std::cell::Cell::new(0);
        let step = || async {
            asked.set(asked.get() + 1);
            if asked.get() < 3 { Err(platform::Error::NoDisplay.into()) } else { Ok(()) }
        };
        assert!(once_there_is_a_display(step).await.is_ok());
        assert_eq!(asked.get(), 3);
        assert!(once_there_is_a_display(|| async { Err(platform::Error::Denied.into()) }).await.is_err());
    }

    #[test]
    fn a_stop_keeps_its_limit_whatever_hangs() {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let server = TestServer::start();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        runtime.spawn_blocking(move || wait.recv());
        let running = Running { server: JoinSet::new(), watchers: runtime.spawn(std::future::pending()) };
        let start = Instant::now();
        stop(runtime, &server.app, Ok(running));
        assert!(start.elapsed() < STOP + Duration::from_secs(1), "{:?}", start.elapsed());
        drop(release);
    }
}
