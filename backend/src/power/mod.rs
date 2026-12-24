//! Standby, rest mode, sleep and wake, idle timers, power off. Spec 08 §1.1 to §1.7, §1.16.

mod routes;

use std::process::ExitCode;

use crate::{
    App,
    foundation::{errors::Result, paths::Paths},
    server::Task,
};

pub use routes::routes;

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

/// Somebody touched a pad. Called at every press: does not block.
pub fn on_input(_app: &App) {}

/// A game took the screen, or left it. Does not block.
pub fn on_session(_app: &App, _is_playing: bool) {}

/// Counts the wakes of the PC: a time measured across two values of it says nothing.
pub fn wake_number(_app: &App) -> u64 {
    0
}

/// Leaves standby whatever the state: a launch may come from a phone while the TV is dark.
pub async fn wake(_app: &App) {}

/// Boot, step `screen`: the screen is on.
pub async fn light_screen(_app: &App) -> Result<()> {
    Ok(())
}

/// Boot, step `power`: takes the idle timers of the desktop, or gives them back.
pub async fn settle(_app: &App) -> Result<()> {
    Ok(())
}

/// The server stops: the desktop gets its idle timers back.
pub async fn give_back(_app: &App) {}

/// `gamecore release-power`: gives back what a server that died still holds.
pub fn release_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
