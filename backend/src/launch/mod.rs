//! Starting a game, following it, freezing it and ending it. The only place that ends a game. Spec 05.
//!
//! docs/architecture/launch.md says which file does what.

mod adoption;
mod cover;
mod ending;
#[cfg(feature = "fake")]
mod fake_game;
mod pipeline;
mod preparation;
mod routes;
mod session_file;
mod session_view;
mod sessions;
mod spawn;
mod switching;
#[cfg(test)]
mod tests;
mod watcher;
mod window;

use crate::{
    App,
    foundation::{Error, RunId, errors::Result, paths::Paths},
    packs::LaunchPlan,
    server::Task,
};

#[cfg(feature = "fake")]
pub use fake_game::fake_game_command;
pub use routes::routes;
pub use session_view::{SessionKind, SessionRow, SessionState, SessionView};
pub use window::clear_screen;

pub struct State {
    sessions: sessions::Sessions,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self { sessions: sessions::Sessions::new(paths) }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("games", watcher::watch)]
}

/// Why a game ends: chooses the sentences, and what is waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The player closed it.
    Closed,
    Sleep,
    PowerOff,
    Update,
    /// GameCore is left for the desktop, or removed.
    Leaving,
}

/// What is on the screen and what is suspended. A snapshot: does not block.
pub fn session(app: &App) -> SessionView {
    app.launch.sessions.view()
}

/// Whether a game has the screen, or is about to. Background work stops then.
pub fn screen_taken(app: &App) -> bool {
    app.launch.sessions.is_screen_taken()
}

/// Refuses while launches are closed, or while one is being prepared, which `session` does not show yet: its
/// saves are being placed. For what must not happen beside a launch: a switch of profile, Discord.
///
/// # Errors
/// 409, in the words a player reads.
pub fn check_free(app: &App) -> Result<()> {
    app.launch.sessions.check_free()
}

/// Starts a program another feature asks for, by the same gate, saves and ending as a game: the settings
/// window of an emulator (`PlanKind::Settings`), the sign-in page of a network (`PlanKind::App`).
///
/// # Errors
/// The refusals of a launch, in the words a player reads. 409 when a game has the screen.
pub async fn start(app: &App, plan: LaunchPlan) -> Result<RunId> {
    let app = app.clone();
    detached(async move { pipeline::start(&app, plan).await }).await
}

/// Freezes the game in front and shows the interface. The browser closes instead.
pub async fn suspend(app: &App) -> Result<()> {
    let app = app.clone();
    detached(async move { switching::suspend(&app).await }).await
}

/// Brings back the game suspended last.
pub async fn resume(app: &App) -> Result<()> {
    let app = app.clone();
    detached(async move { switching::resume(&app, None).await }).await
}

/// Ends one game: its saves are written and given back before this returns.
pub async fn end(app: &App, run: RunId, why: Why) -> Result<()> {
    let Some(session) = app.launch.sessions.get(run) else { return Ok(()) };
    let app = app.clone();
    detached(async move { ending::end(&app, &session, why).await }).await
}

/// Ends them all. Gives those that would not end.
pub async fn end_all(app: &App, why: Why) -> Vec<RunId> {
    let of_task = app.clone();
    let ended = detached(async move { Ok(ending::end_all(&of_task, why).await) }).await;
    ended.unwrap_or_else(|error| {
        log::error!("closing the games: {}", error.words());
        app.launch.sessions.all().iter().map(|session| session.run).collect()
    })
}

/// Refuses every launch with this sentence, until `open_gate`: the PC is about to sleep.
pub fn close_gate(app: &App, sentence: &str) {
    app.launch.sessions.set_gate(Some(sentence));
}

pub fn open_gate(app: &App) {
    app.launch.sessions.set_gate(None);
}

/// Finds the games a former server left running. Before the port opens, so that nobody is told that nothing
/// runs. An error is logged and the start goes on.
pub async fn adopt(app: &App) -> Result<()> {
    adoption::adopt(app).await;
    Ok(())
}

/// To its end, even when who asked has gone: half a suspend would leave a game frozen that nobody knows of.
async fn detached<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    tokio::spawn(work).await?
}

/// `None` for what its package has not written yet, which is then nothing to do.
// ponytail: goes with the last `Error::not_ready` of packs, ports and profiles.
fn until_written<T>(answer: Result<T>) -> Result<Option<T>> {
    match answer {
        Err(error) if error.words() == Error::not_ready().words() => Ok(None),
        answer => answer.map(Some),
    }
}
