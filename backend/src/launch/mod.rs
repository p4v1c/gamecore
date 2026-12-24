//! Starting a game, following it, freezing it and ending it. The only place that ends a game. Spec 05.

mod routes;
mod session_view;

use crate::{
    App,
    foundation::{Error, RunId, errors::Result, paths::Paths},
    packs::LaunchPlan,
    server::Task,
};

pub use routes::routes;
pub use session_view::{SessionKind, SessionRow, SessionState, SessionView};

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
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
pub fn session(_app: &App) -> SessionView {
    SessionView::default()
}

/// Whether a game has the screen, or is about to. Background work stops then.
pub fn screen_taken(app: &App) -> bool {
    session(app).front.is_some()
}

/// Starts a program another feature asks for, by the same gate, saves and ending as a game: the settings
/// window of an emulator (`PlanKind::Settings`), the sign-in page of a network (`PlanKind::App`).
///
/// # Errors
/// The refusals of a launch, in the words a player reads. 409 when a game has the screen.
pub async fn start(_app: &App, _plan: LaunchPlan) -> Result<RunId> {
    Err(Error::not_ready())
}

/// Freezes the game in front and shows the interface.
pub async fn suspend(_app: &App) -> Result<()> {
    Err(Error::not_ready())
}

/// Brings back the game suspended last.
pub async fn resume(_app: &App) -> Result<()> {
    Err(Error::not_ready())
}

/// Ends one game: its saves are written and given back before this returns.
pub async fn end(_app: &App, _run: RunId, _why: Why) -> Result<()> {
    Err(Error::not_ready())
}

/// Ends them all. Gives those that would not end.
pub async fn end_all(_app: &App, _why: Why) -> Vec<RunId> {
    Vec::new()
}

/// Refuses every launch with this sentence, until `open_gate`: the PC is about to sleep.
pub fn close_gate(_app: &App, _sentence: &str) {}

pub fn open_gate(_app: &App) {}

/// Finds the games a former server left running. Before the port opens, so that nobody is told that nothing
/// runs. An error is logged and the start goes on.
pub async fn adopt(_app: &App) -> Result<()> {
    Ok(())
}

/// `gamecore fake-game`: the game of the sandbox and of the tests.
#[cfg(feature = "fake")]
pub fn fake_game_command(_args: &[String]) -> std::process::ExitCode {
    crate::cli::not_ready()
}
