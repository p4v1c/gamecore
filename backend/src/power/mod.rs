//! Standby, rest mode, sleep and wake, idle timers, power off. Spec 08 §1.1 to §1.7, §1.16.
//!
//! `stages` and `rest_state` decide and are pure; `standby`, `sleep` and `rest` do what they say.

mod complaints;
mod idle_timers;
mod note;
mod rest;
mod rest_state;
mod routes;
mod saving;
mod settings;
mod sleep;
mod stages;
mod standby;
#[cfg(test)]
mod tests;
mod wake_rights;

use std::{
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicU64},
    time::Instant,
};

use platform::{WakeMark, roots::Roots};
use serde_json::{Map, Value};
use tokio::sync::Notify;

use self::{complaints::Complaints, note::Note, rest_state::RestState, stages::Stages, wake_rights::Rights};
use crate::{
    App,
    foundation::{errors::Result, json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use routes::routes;

pub struct State {
    settings: JsonStore<Map<String, Value>>,
    stages: Mutex<Stages>,
    rest: Mutex<RestState>,
    /// Woken when the interface is black. A new one for each time the screen goes dark: a late answer to the
    /// time before says nothing.
    dark: Mutex<Arc<Notify>>,
    /// Lighting and darkening, one at a time.
    screen: tokio::sync::Mutex<()>,
    /// Sleeps and wakes, one at a time: a wake waits for the end of its sleep.
    sleeps: tokio::sync::Mutex<()>,
    timers_note: Arc<Mutex<Note>>,
    plan_note: Arc<Mutex<Note>>,
    wake_mark: Mutex<WakeMark>,
    rights: Mutex<Rights>,
    wakes: AtomicU64,
    complaints: Complaints,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            settings: JsonStore::new(paths.config_file("standby.json"), |_| {}),
            stages: Mutex::new(Stages::new(Instant::now())),
            rest: Mutex::default(),
            dark: Mutex::default(),
            screen: tokio::sync::Mutex::default(),
            sleeps: tokio::sync::Mutex::default(),
            timers_note: Arc::new(Mutex::new(timers_note(paths))),
            plan_note: Arc::new(Mutex::new(plan_note(paths))),
            wake_mark: Mutex::default(),
            rights: Mutex::default(),
            wakes: AtomicU64::new(0),
            complaints: Complaints::default(),
        }
    }
}

fn timers_note(paths: &Paths) -> Note {
    Note::new(paths.config_file("display-timeout-handoff.json"))
}

fn plan_note(paths: &Paths) -> Note {
    Note::new(paths.config_file("power-plan-handoff.json"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![
        Task::new("standby", standby::watch),
        Task::new("sleep", sleep::follow),
        Task::new("wake rights", wake_rights::watch),
    ]
}

/// Somebody touched a pad. Called at every press: does not block.
pub fn on_input(app: &App) {
    standby::on_input(app);
}

/// A game took the screen, or left it. Does not block.
pub fn on_session(app: &App) {
    // Idle time begins when the game ends, and a game that has just begun was asked for.
    lock(&app.power.stages).touch(Instant::now());
}

/// Leaves standby whatever the state: a launch may come from a phone while the TV is dark.
pub async fn wake(app: &App) {
    standby::exit(app).await;
}

/// Boot, step `screen`: the screen is on. The server before may have left the TV dark.
pub async fn light_screen(app: &App) -> Result<()> {
    standby::light(app).await
}

/// Boot, step `power`: takes the idle timers of the desktop, or gives them back.
pub async fn settle(app: &App) -> Result<()> {
    standby::settle_timers(app).await
}

/// Whether a console shows the desktop of its own session: no interface hears the pads there.
pub fn is_on_desktop(app: &App) -> bool {
    let is_here = app.config.is_console && !app.machine.power.is_desktop_apart();
    is_here && lock(&app.power.stages).is_on_desktop
}

/// The server stops: the desktop gets its idle timers back.
pub async fn give_back(app: &App) {
    // `settle_timers` reads that the server stops.
    if let Err(error) = standby::settle_timers(app).await {
        log::warn!("the idle timers of the PC are not given back: {}", error.words());
    }
}

/// `gamecore release-power`: gives back what a server that died still holds.
pub fn release_command(args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: gamecore release-power");
        return ExitCode::from(2);
    }
    let paths = Paths::new(Roots::find());
    let screen = platform::real().screen;
    let timers = idle_timers::release(&*screen, &timers_note(&paths));
    let plan = saving::restore(&*screen, &plan_note(&paths), false);
    let mut code = ExitCode::SUCCESS;
    for (what, answer) in [("the idle timers", timers), ("the power plan", plan)] {
        if let Err(error) = answer {
            eprintln!("gamecore: {what}: {}", error.words());
            code = ExitCode::FAILURE;
        }
    }
    code
}
