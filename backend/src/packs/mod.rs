//! The catalogue: what a pack may say, the packs of this PC, the grid made from them, and the settings
//! written for emulators. Spec 07 §1.1 to §1.5, §1.7 to §1.9, §1.13 to §1.16.

mod backup;
mod catalogue;
mod check;
mod loader;
mod merge;
mod ota;
mod pack;
pub mod pads;
mod plan;
mod routes;
mod seed;
mod tile;

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use platform::Places;

use crate::{
    App,
    foundation::{PackId, errors::Result, json_store::JsonStore, paths::Paths, worker::Deadline},
    server::Task,
};

pub use catalogue::{
    ListedPack, PackOrigin, add_tiles, every_pack, logo_file, merge_grid, pictures, remove_tiles, tiles,
};
use catalogue::{Rows, launcher_here};
pub use check::check_command;
pub use pack::*;
pub use plan::{LaunchPlan, PlanKind, PortScript, launch_plan};
pub use routes::routes;
pub use seed::{check_place, config_folder, seed_files_present, write_seed};
pub use tile::{Tile, TileConsole, TileFullscreen, TileUsb};

pub struct State {
    loader: loader::Loader,
    systems: Rows,
    apps: Rows,
    /// Ids the owner took off the grid.
    removed: JsonStore<BTreeSet<String>>,
    /// Held by whoever changes the grid, which reads three files and writes two, or the packs of the channel.
    grid: Mutex<()>,
    settings: Mutex<()>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            loader: loader::Loader::default(),
            systems: Rows::new(paths.config_file("systems.json"), |_| {}),
            apps: Rows::new(paths.config_file("apps.json"), |_| {}),
            removed: JsonStore::new(paths.config_file("catalog-removed.json"), |_| {}),
            grid: Mutex::default(),
            settings: Mutex::default(),
        }
    }
}

/// To hold from the reading of an emulator's settings file to its writing: two pads, a pad and a launch, or a
/// pad and the saves of a profile may want the same file at once, and the second would undo the first.
// ponytail: one for all emulators, one per file if a slow disk makes pads wait.
pub fn settings_alone(app: &App) -> MutexGuard<'_, ()> {
    app.packs.settings.lock().unwrap_or_else(PoisonError::into_inner)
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

/// Why this game cannot start: a check of `launch.requires` failed. Blocks.
///
/// No pack of this version has one: they are refused as they are loaded.
pub fn unmet_requirement(_app: &App, _plan: &LaunchPlan) -> Option<String> {
    None
}

/// Runs `launch.prepare`. Gives a remark for the player. Blocks.
///
/// No pack of this version has any: they are refused as they are loaded.
pub fn prepare(_app: &App, _plan: &LaunchPlan, _deadline: &Deadline) -> Result<Option<String>> {
    Ok(None)
}

#[cfg(test)]
mod testing;
