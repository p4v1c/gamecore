//! Native ports: scripts in a ROM folder that are games of their own, and MAME command files. Spec 02 §1.7,
//! §1.8; 05 §1.8, §1.9.

use std::{path::Path, process::ExitCode};

use crate::{
    App,
    foundation::{Error, errors::Result, paths::Paths},
    packs::{LaunchPlan, Tile},
    server::Task,
};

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

/// The launch of a script. `Ok(None)`: this file is not a port, the emulator runs it. A refusal says how to
/// allow it. Blocks.
pub fn plan(_app: &App, _tile: &Tile, _rom: &Path) -> Result<Option<LaunchPlan>> {
    Err(Error::not_ready())
}

/// `gamecore port <...>`, called `gamecore-port` by people.
pub fn port_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
