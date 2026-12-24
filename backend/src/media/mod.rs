//! Covers, pictures, clips and texts of the games: found, encoded, kept and fetched ahead. Spec 03.

pub mod content;
pub mod encode;
pub mod kinds;
pub mod matching;
mod routes;

use std::process::ExitCode;

use crate::{
    App,
    foundation::{SystemId, paths::Paths},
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

/// Fetches what is missing for this system, later and when nobody plays. Called when its list changed. Does
/// not block.
pub fn fetch_ahead(_app: &App, _system: &SystemId) {}

/// `gamecore build-media-index`: the LaunchBox index.
pub fn build_index_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
