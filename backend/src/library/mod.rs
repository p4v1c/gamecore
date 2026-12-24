//! The grid, the games of a console, disc images, logos and pictures, external disks, and what a game says
//! about itself. Spec 02 but ports.

mod routes;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use serde::Serialize;

use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, paths::Paths},
    packs::Tile,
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

/// One game of a list, as `GET /systems/{id}/games` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Game {
    pub filename: String,
    pub display_name: String,
    /// Absolute, links not followed. `/games/launch` gets it back.
    pub path: PathBuf,
    pub size: u64,
    /// Upper case, without the dot.
    pub ext: String,
}

/// What a game says about itself. Everything is `None` for a file that says nothing or cannot be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameIds {
    /// The identity of the pack's `perGame.key`: names settings files already on the players' disks.
    pub game_id: Option<String>,
    /// Serial of the disc or of the installed game.
    pub serial: Option<String>,
    /// The title written in the game.
    pub title: Option<String>,
}

/// Blocks.
pub fn find(_app: &App, _system: &SystemId) -> Option<Tile> {
    None
}

/// The games of one system, the native ports among them. Blocks.
pub fn list(_app: &App, _system: &SystemId) -> Result<Vec<Game>> {
    Err(Error::not_ready())
}

/// Reads the game's own file, never the internet. Blocks.
pub fn ids(_app: &App, _tile: &Tile, _rom: &Path) -> GameIds {
    GameIds::default()
}

/// The next `list` reads the folder again.
pub fn forget_list(_app: &App, _system: &SystemId) {}

/// `gamecore split-systems`: moves the games of a tile that became several.
pub fn split_systems_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}

/// `gamecore import-data`: brings the folder of another GameCore here.
pub fn import_data_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
