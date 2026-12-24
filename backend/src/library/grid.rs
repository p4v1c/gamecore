//! The grid as the interface gets it: the tiles, their pictures, and how many games each has. Spec 02 §1.1.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde::Serialize;

use super::{Game, games, pictures};
use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, paths::Paths},
    packs::{self, Tile},
};

/// A disk that sleeps takes some seconds to answer.
pub const LIMIT: Duration = Duration::from_secs(20);
/// The home screen waits for the counts no longer than this: a tile is worth more than its number.
const COUNT_LIMIT: Duration = Duration::from_secs(2);

#[derive(Serialize)]
pub struct Row {
    #[serde(flatten)]
    tile: Tile,
    art: BTreeMap<String, String>,
    /// Absent for an application, and when its disk did not answer in time.
    #[serde(rename = "gameCount", skip_serializing_if = "Option::is_none")]
    game_count: Option<usize>,
}

/// One game of `GET /games?systems=all`.
#[derive(Serialize)]
pub struct FoundGame {
    #[serde(flatten)]
    game: Game,
    system_id: SystemId,
}

fn row(paths: &Paths, mut tile: Tile, game_count: Option<usize>) -> Row {
    let kind = if tile.is_app() { "app" } else { "emulator" };
    tile.kind.get_or_insert_with(|| kind.to_owned());
    Row { art: pictures::addresses(paths, tile.id.as_str()), tile, game_count }
}

pub async fn rows(app: &App) -> Result<Vec<Row>> {
    let of_worker = app.clone();
    let tiles = app.workers.run("library", LIMIT, move || packs::tiles(&of_worker)).await?;
    let counts = counts(app, &tiles).await;
    let paths = app.paths.clone();
    let make = move || {
        let row = |tile: &Tile| row(&paths, tile.clone(), counts.get(&tile.id).copied());
        Ok::<_, Error>(tiles.iter().map(row).collect())
    };
    app.workers.run("library", LIMIT, make).await
}

/// Counted apart, so that a disk that hangs never holds the grid back.
async fn counts(app: &App, tiles: &Arc<[Tile]>) -> HashMap<SystemId, usize> {
    let counts = Arc::new(Mutex::new(HashMap::new()));
    let (of_worker, tiles, found) = (app.clone(), tiles.clone(), counts.clone());
    let count = move || {
        for tile in tiles.iter().filter(|tile| !tile.is_app()) {
            let count = games::list(&of_worker, tile).len();
            found.lock().unwrap_or_else(PoisonError::into_inner).insert(tile.id.clone(), count);
        }
        Ok::<_, Error>(())
    };
    if let Err(late) = app.workers.run("game counts", COUNT_LIMIT, count).await {
        log::warn!("the games are not all counted: {}", late.words());
    }
    counts.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub async fn one_row(app: &App, id: String) -> Result<Row> {
    let of_worker = app.clone();
    let make = move || Ok::<_, Error>(row(&of_worker.paths, tile(&of_worker, &id)?, None));
    app.workers.run("library", LIMIT, make).await
}

/// Case is ignored. Blocks.
pub fn tile(app: &App, id: &str) -> Result<Tile> {
    let tiles = packs::tiles(app)?;
    let found = tiles.iter().find(|tile| tile.id.as_str().eq_ignore_ascii_case(id));
    found.cloned().ok_or_else(|| Error::not_found("System not found"))
}

/// Of every console, in the order of the grid. Blocks.
pub fn every_game(app: &App, tiles: &[Tile]) -> Vec<FoundGame> {
    let of_tile = |tile: &Tile| {
        let system_id = tile.id.clone();
        let games = games::list(app, tile);
        let games: Vec<_> = games.iter().cloned().collect();
        games.into_iter().map(move |game| FoundGame { game, system_id: system_id.clone() })
    };
    tiles.iter().flat_map(of_tile).collect()
}
