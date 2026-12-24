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

/// What reads the folders of games: a disk that hangs, or a file nobody expected, costs the lists only.
pub const GAMES: &str = "games";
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

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::server::testing::TestServer;

    #[tokio::test]
    async fn a_row_says_how_many_games_it_has_and_an_application_does_not() {
        let server = TestServer::start();
        let folder = server.app.paths.roots().data.join("emu/nes");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.nes"), "").unwrap();
        let tiles: Arc<[Tile]> = serde_json::from_value::<Vec<Tile>>(json!([
            {"id": "nes", "type": "emulator", "romsPath": "emu/nes/", "extensions": ["*.nes"], "mine": 1},
            {"id": "snes", "type": "emulator", "romsPath": "emu/unplugged/"},
            {"id": "youtube", "type": "application"},
        ]))
        .unwrap()
        .into();
        let counts = counts(&server.app, &tiles).await;
        let rows: Vec<serde_json::Value> = tiles
            .iter()
            .map(|tile| json!(row(&server.app.paths, tile.clone(), counts.get(&tile.id).copied())))
            .collect();
        assert_eq!((&rows[0]["gameCount"], &rows[1]["gameCount"]), (&json!(1), &json!(0)));
        assert_eq!((&rows[0]["kind"], &rows[2]["kind"]), (&json!("emulator"), &json!("app")));
        assert!(rows[2].get("gameCount").is_none() && rows[0]["mine"] == 1 && rows[0]["art"] == json!({}));
        let every = json!(every_game(&server.app, &tiles));
        assert_eq!((&every[0]["filename"], &every[0]["system_id"]), (&json!("a.nes"), &json!("nes")));
    }

    #[tokio::test]
    async fn folders_of_games_that_hang_do_not_hold_the_grid_and_its_logos() {
        let server = TestServer::start();
        for _ in 0..3 {
            let hang = || {
                std::thread::sleep(Duration::from_secs(2));
                Ok::<_, Error>(())
            };
            server.app.workers.run(GAMES, Duration::from_millis(50), hang).await.unwrap_err();
        }
        assert_eq!(server.get("/api/games?systems=all").await.status.as_u16(), 503);
        assert_eq!(server.get("/assets/logos/absent.png").await.status.as_u16(), 404);
    }
}
