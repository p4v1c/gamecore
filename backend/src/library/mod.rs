//! The grid, the games of a console, disc images, logos and pictures, external disks, and what a game says
//! about itself. Spec 02 but ports.

mod disks;
mod games;
mod grid;
mod ids;
mod import;
mod pictures;
mod routes;
mod split;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::ExitCode,
};

use serde::Serialize;

use crate::{
    App,
    foundation::{PackId, SystemId, errors::Result, paths::Paths},
    packs::{self, Pack, Tile},
    server::Task,
};

pub use ids::names::{media_key, normalize, title_in};
pub use routes::routes;

#[derive(Default)]
pub struct State {
    lists: games::Lists,
    checksums: ids::Checksums,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("disks", disks::watch)]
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
    /// The same as the databases know it: its first line, without `™`.
    pub search_title: Option<String>,
}

/// Case is ignored. Blocks.
pub fn find(app: &App, system: &SystemId) -> Option<Tile> {
    grid::tile(app, system.as_str()).ok()
}

/// The games of one system, the native ports among them. Blocks.
pub fn list(app: &App, system: &SystemId) -> Result<Vec<Game>> {
    Ok(games::list(app, &grid::tile(app, system.as_str())?).to_vec())
}

/// The files of a disc that are not listed, in lower case, each with the listed one that stands for it:
/// hours counted under the old name belong to it. Blocks.
pub fn shown_instead(app: &App, tile: &Tile) -> HashMap<String, String> {
    games::shown_instead(app, tile)
}

/// Reads the game's own file, never the internet. Blocks.
pub fn ids(app: &App, tile: &Tile, rom: &Path) -> GameIds {
    let pack = pack_of(app, tile);
    let format = pack.as_ref().and_then(|pack| pack.local_media.as_ref()).map(|media| media.format);
    let kind = pack.as_ref().and_then(|pack| pack.per_game.as_ref()).and_then(|settings| settings.key);
    ids::read(format, kind, rom, &app.library.checksums)
}

/// The picture inside the game, a PNG. Blocks.
pub fn icon(app: &App, tile: &Tile, rom: &Path) -> Option<Vec<u8>> {
    ids::formats::icon(pack_of(app, tile)?.local_media.as_ref()?.format, rom)
}

fn pack_of(app: &App, tile: &Tile) -> Option<std::sync::Arc<Pack>> {
    packs::pack(app, &PackId::parse(&tile.id.as_str().to_lowercase())?)
}

/// The next `list` reads the folder again.
pub fn forget_list(app: &App, system: &SystemId) {
    app.library.lists.forget(system);
}

/// `gamecore split-systems`: moves the games of a tile that became several.
pub fn split_systems_command(args: &[String]) -> ExitCode {
    split::command(args)
}

/// `gamecore import-data`: brings the folder of another GameCore here.
pub fn import_data_command(args: &[String]) -> ExitCode {
    import::command(args)
}
