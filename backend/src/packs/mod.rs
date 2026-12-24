//! The catalogue: what a pack may say, the packs of this PC, the grid made from them, and the settings
//! written for emulators. Spec 07 §1.1 to §1.5, §1.7 to §1.9, §1.13 to §1.16.

mod catalogue;
mod pack;
pub mod pads;
mod plan;
mod routes;
mod tile;

use std::{path::Path, process::ExitCode, sync::Arc};

use crate::{
    App,
    foundation::{Error, PackId, errors::Result, paths::Paths, worker::Deadline},
    server::Task,
};

pub use catalogue::{
    ListedPack, PackOrigin, add_tiles, every_pack, merge_grid, remove_tiles, seed_files_present, write_seed,
};
pub use pack::*;
pub use plan::{LaunchPlan, PlanKind, PortScript};
pub use routes::routes;
pub use tile::{Tile, TileConsole, TileFullscreen, TileUsb};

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

/// Blocks the first time.
pub fn pack(_app: &App, _id: &PackId) -> Option<Arc<Pack>> {
    None
}

/// The pack that owns the program: `sharesEmulator`, else itself. Blocks the first time.
pub fn owner(app: &App, id: &PackId) -> Option<Arc<Pack>> {
    let found = pack(app, id)?;
    match &found.shares_emulator {
        Some(owner) => pack(app, owner),
        None => Some(found),
    }
}

/// Every row of `systems.json` and `apps.json`, in their order. Blocks.
///
/// # Errors
/// A `systems.json` that cannot be read is a refusal that names the file.
pub fn tiles(_app: &App) -> Result<Arc<[Tile]>> {
    Err(Error::not_ready())
}

/// How the emulator of a tile starts this game, or the program itself for an application. A refusal says
/// what is not installed. Blocks.
pub fn launch_plan(_app: &App, _tile: &Tile, _rom: Option<&Path>) -> Result<LaunchPlan> {
    Err(Error::not_ready())
}

/// Why this game cannot start: a check of `launch.requires` failed. Blocks.
pub fn unmet_requirement(_app: &App, _plan: &LaunchPlan) -> Option<String> {
    None
}

/// Runs `launch.prepare`. Gives a remark for the player. Blocks.
pub fn prepare(_app: &App, _plan: &LaunchPlan, _deadline: &Deadline) -> Result<Option<String>> {
    Err(Error::not_ready())
}

/// `gamecore check-packs [folder]`.
pub fn check_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
