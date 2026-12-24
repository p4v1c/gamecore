//! Installing, updating and removing the programs of the packs, one at a time, with what is needed to undo
//! an interrupted one. Spec 07 §1.6, §1.12.

mod archive;
mod builds;
mod glob;
mod parts;
mod programs;
mod routes;
mod store;
mod web;

use std::process::ExitCode;

use crate::{
    App,
    foundation::{PackId, errors::Result, paths::Paths},
    server::Task,
};

pub use routes::routes;

#[derive(Default)]
pub struct State {
    #[cfg(any(test, feature = "fake"))]
    web: web::Pretended,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramState {
    Installed,
    Missing,
    /// The pack installs nothing: it is always there, or runs native ports only.
    NothingToInstall,
    /// The system could not tell. Never treat it as `Missing`.
    Unknown,
}

/// Blocks.
pub fn program_state(_app: &App, _pack: &PackId) -> ProgramState {
    ProgramState::Unknown
}

/// Finishes or undoes an install the power cut interrupted. Blocks; called once, beside the server.
pub fn recover(_app: &App) -> Result<()> {
    Ok(())
}

/// `gamecore emu <list, install, update, remove, configure, ...>`, called `gamecore-emu` by people.
pub fn emu_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
