//! Discord over a game: its window, the pad it holds, and the sound of the PC without it. Spec 09 §1.8.

mod routes;

use std::process::ExitCode;

use serde_json::{Value, json};

use crate::{
    App,
    foundation::{Error, errors::Result, paths::Paths},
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

/// The body of `discord:state`: the switches of its page, and `open`. Does not block.
pub fn state(_app: &App) -> Value {
    json!({"open": false})
}

/// Opens it over the game, or closes it.
pub async fn toggle(_app: &App) -> Result<()> {
    Err(Error::not_ready())
}

/// Closes it before a launch, without giving the pad back to the game under it.
pub async fn hide(_app: &App) {}

/// `gamecore share-sound --exclude <pid>`: the sound of the PC without that program, on stdout.
pub fn share_sound_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
