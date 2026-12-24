//! The catalogue: what a pack may say, the packs of this PC, the grid made from them, and the settings
//! written for emulators. Spec 07 §1.1 to §1.5, §1.7 to §1.9, §1.13 to §1.16.

mod backup;
mod catalogue;
mod loader;
mod merge;
mod pack;
pub mod pads;
mod plan;
mod routes;
mod seed;
mod tile;

use std::{
    collections::BTreeSet,
    path::Path,
    process::ExitCode,
    sync::{Arc, Mutex},
};

use platform::Places;

use crate::{
    App,
    foundation::{Error, PackId, errors::Result, json_store::JsonStore, paths::Paths, worker::Deadline},
    server::Task,
};

pub use catalogue::{
    ListedPack, PackOrigin, add_tiles, every_pack, logo_file, merge_grid, pictures, remove_tiles, tiles,
};
use catalogue::{Rows, launcher_here};
pub use pack::*;
pub use plan::{LaunchPlan, PlanKind, PortScript};
pub use routes::routes;
pub use seed::{check_place, config_folder, seed_files_present, write_seed};
pub use tile::{Tile, TileConsole, TileFullscreen, TileUsb};

pub struct State {
    loader: loader::Loader,
    systems: Rows,
    apps: Rows,
    /// Ids the owner took off the grid.
    removed: JsonStore<BTreeSet<String>>,
    /// Held by whoever changes the grid: it reads three files and writes two.
    grid: Mutex<()>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            loader: loader::Loader::default(),
            systems: Rows::new(paths.config_file("systems.json"), |_| {}),
            apps: Rows::new(paths.config_file("apps.json"), |_| {}),
            removed: JsonStore::new(paths.config_file("catalog-removed.json"), |_| {}),
            grid: Mutex::default(),
        }
    }
}

/// What the tokens of a pack stand for. `app_ids`: its Flatpak ids, or none.
fn places(app: &App, app_ids: &[String]) -> Places {
    let roots = app.paths.roots();
    Places {
        root: roots.root.clone(),
        data: roots.data.clone(),
        home: roots.home.clone(),
        app_ids: app_ids.to_vec(),
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

/// Blocks the first time.
pub fn pack(app: &App, id: &PackId) -> Option<Arc<Pack>> {
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    packs.get(id).map(|found| found.pack.clone())
}

/// The pack that owns the program: `sharesEmulator`, else itself. Blocks the first time.
pub fn owner(app: &App, id: &PackId) -> Option<Arc<Pack>> {
    let found = pack(app, id)?;
    match &found.shares_emulator {
        Some(owner) => pack(app, owner),
        None => Some(found),
    }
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

#[cfg(test)]
mod testing;
