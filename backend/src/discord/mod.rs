//! Discord over a game: its window, the pad it holds, and the sound of the PC without it. Spec 09 §1.8.
//!
//! It is GameCore's browser in a program of its own, hidden and kept running: a session would be frozen off
//! the screen, and the call cut. docs/architecture/discord.md

mod line;
mod routes;
mod screen;
mod share_sound;
mod switches;
#[cfg(test)]
mod tests;
mod under;
mod window;

use std::time::Duration;

use serde_json::Value;

use crate::{
    App,
    foundation::{errors::Result, paths::Paths},
    server::Task,
};

pub use routes::routes;
pub use share_sound::command as share_sound_command;

/// Its name for the sound system, as a game has the id of its console.
pub const SOUND_ID: &str = "discord";

pub struct State {
    switches: switches::Switches,
    screen: screen::Screen,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self { switches: switches::Switches::new(paths), screen: screen::Screen::default() }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("the switches of Discord", switches::read_at_start)]
}

/// The body of `discord:state`: the switches of its page, and `open`. Does not block.
pub fn state(app: &App) -> Value {
    screen::state(app)
}

/// Whether it has the screen and the pad, or is about to. Does not block.
pub fn is_open(app: &App) -> bool {
    app.discord.screen.is_open()
}

/// Whether this process is one of its program. Blocks for some system calls. "No" while it opens or closes.
pub fn is_its_process(app: &App, pid: u32) -> bool {
    app.discord.screen.is_its_process(pid)
}

/// Opens it over the game, or closes it and gives the game back. Switched off in Settings: nothing.
pub async fn toggle(app: &App) -> Result<()> {
    let app = app.clone();
    to_its_end(async move { screen::toggle(&app).await }).await?
}

/// Closes it before a launch, without giving the pad back to the game under it. A call goes on.
pub async fn hide(app: &App) {
    let app = app.clone();
    let hidden = to_its_end(async move { screen::hide(&app, false).await }).await;
    if let Err(error) = hidden {
        log::error!("Discord was not hidden: {}", error.words());
    }
}

/// Ends its program, and a call with it: before a sleep, or as GameCore is left. The game under it stays
/// suspended. `patience`: what it gets to save the sign-in before it is killed.
pub async fn close(app: &App, patience: Duration) {
    let app = app.clone();
    let closed = to_its_end(async move { screen::close(&app, false, patience).await }).await;
    if let Err(error) = closed {
        log::error!("Discord was not closed: {}", error.words());
    }
}

/// Even when who asked has gone: half a move would leave a game frozen under nothing.
async fn to_its_end<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Result<T> {
    Ok(tokio::spawn(work).await?)
}
