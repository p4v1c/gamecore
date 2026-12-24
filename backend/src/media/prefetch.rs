//! Fetches covers, texts and pictures before anyone looks, when nobody plays. Spec 03 §2.8.

use std::{
    collections::HashSet,
    io,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::{sync::Notify, time::sleep};

use super::{
    covers, encode, files,
    game::Game,
    manifest::{Manifest, at},
    texts,
};
use crate::{
    App, discord,
    foundation::{SystemId, errors::Result, worker::Slow},
    launch, library,
    packs::{self, Tile},
};

/// The grid appears first.
const START: Duration = Duration::from_secs(15);
const LOOK_AGAIN: Duration = Duration::from_secs(5);
const LIST: Duration = Duration::from_secs(120);
const PICTURE: Duration = Duration::from_secs(600);
const ENCODE: Duration = Duration::from_secs(120);

#[derive(Default)]
pub struct Queue {
    waiting: Mutex<Waiting>,
    wake: Notify,
}

#[derive(Default)]
struct Waiting {
    systems: Vec<SystemId>,
    /// System in lower case, and game: a list is read each time the grid opens.
    seen: HashSet<(String, String)>,
}

impl Queue {
    /// Does not block.
    pub fn add(&self, systems: impl IntoIterator<Item = SystemId>) {
        self.change(|waiting| waiting.systems.extend(systems));
    }

    fn change<T>(&self, change: impl FnOnce(&mut Waiting) -> T) -> T {
        let done = change(&mut self.waiting.lock().unwrap_or_else(PoisonError::into_inner));
        self.wake.notify_one();
        done
    }

    fn take(&self) -> Vec<SystemId> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut waiting.systems)
    }
}

pub async fn run(app: App) {
    sleep(START).await;
    queue_all(&app).await;
    let mut is_migrated = false;
    loop {
        let systems = app.media.prefetch.take();
        if !systems.is_empty() {
            for system in systems {
                work_on(&app, system).await;
            }
        } else if is_migrated {
            app.media.prefetch.wake.notified().await;
        } else {
            // The grid is as full as it will get: the moment to use the processor.
            is_migrated = true;
            migrate_covers(&app).await;
        }
    }
}

/// The whole library once more: a source that was missing has come.
pub async fn again(app: &App) {
    app.media.prefetch.change(|waiting| waiting.seen.clear());
    queue_all(app).await;
}

async fn queue_all(app: &App) {
    match emulator_tiles(app).await {
        Ok(tiles) => app.media.prefetch.add(tiles.into_iter().map(|tile| tile.id)),
        Err(error) => log::warn!("no picture is fetched ahead: {}", error.words()),
    }
}

/// The tiles that have games. An application has none.
pub async fn emulator_tiles(app: &App) -> Result<Vec<Tile>> {
    let copy = app.clone();
    let tiles = app.workers.run("library", LIST, move || packs::tiles(&copy)).await?;
    let has_games = |tile: &&Tile| tile.kind.as_deref() == Some("emulator") && tile.roms_path.is_some();
    Ok(tiles.iter().filter(has_games).cloned().collect())
}

/// Covers and texts of its new games first, for a full grid; then what a theme draws beside them.
async fn work_on(app: &App, system: SystemId) {
    let copy = app.clone();
    let id = system.clone();
    let listed = app.workers.run("library", LIST, move || -> Result<Vec<Game>> {
        let Some(tile) = library::find(&copy, &id).filter(|tile| tile.kind.as_deref() != Some("app")) else {
            return Ok(Vec::new());
        };
        let names = library::list(&copy, &id)?.into_iter().map(|game| game.filename);
        let system = id.as_str().to_lowercase();
        let new: Vec<String> = {
            let mut waiting = copy.media.prefetch.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            names.filter(|name| waiting.seen.insert((system.clone(), name.clone()))).collect()
        };
        Ok(new.iter().map(|name| Game::of(&copy, &tile, name)).collect())
    });
    let games = match listed.await {
        Ok(games) if !games.is_empty() => Arc::new(games),
        Ok(_) => return,
        Err(error) => return log::warn!("{system}: nothing is fetched ahead: {}", error.words()),
    };
    let next = Arc::new(Mutex::new(games.as_ref().clone().into_iter()));
    let one_after_another = || async {
        loop {
            let game = next.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some(game) = game else { return };
            wait_for_screen(app).await;
            let name = game.name.clone();
            let cover = covers::cover(app, game.clone(), false).await.map(|_| ());
            let text = texts::text(app, game).await.map(|_| ());
            for error in [cover, text].into_iter().filter_map(std::result::Result::err) {
                log::debug!("{name} is not fetched ahead: {}", error.words());
            }
        }
    };
    // At most this many games at once.
    tokio::join!(one_after_another(), one_after_another(), one_after_another());
    for game in games.iter() {
        warm(app, game).await;
    }
    log::info!("{system}: {} new games looked at", games.len());
}

/// What the themes draw: the faces of the box, the scenes. Never a scrape: the manifest names them all.
async fn warm(app: &App, game: &Game) {
    let folder = game.folder(&app.paths);
    let Some(manifest) = Manifest::read(&folder).filter(|manifest| manifest.found) else { return };
    for slug in &app.config.warm_media {
        let is_missing = manifest
            .media
            .get(slug.as_str())
            .is_some_and(|medium| !medium.blank && files::on_disk(game, app, medium).is_none());
        if is_missing {
            wait_for_screen(app).await;
            if let Err(error) = fetch(app, game, slug).await {
                log::debug!("{slug} of {}: {}", game.name, error.words());
            }
        }
    }
}

/// One file of a game, under its lock.
pub async fn fetch(app: &App, game: &Game, slug: &str) -> Result<Option<std::path::PathBuf>> {
    let lock = app.media.lock(game).await;
    let (app_, game, slug) = (app.clone(), game.clone(), slug.to_owned());
    let work = move || {
        let _lock = lock;
        Ok::<_, io::Error>(files::fetch(&app_, &game, &slug))
    };
    app.workers.run_slow(Slow::Downloads, PICTURE, work).await
}

async fn migrate_covers(app: &App) {
    let covers = app.paths.covers();
    let found = app.workers.run("covers", LIST, move || Ok::<_, io::Error>(encode::remaining(&covers))).await;
    let pictures = found.unwrap_or_default();
    let count = pictures.len();
    for picture in pictures {
        wait_for_screen(app).await;
        let work = move || Ok::<_, io::Error>(encode::to_webp(&picture));
        if let Err(error) = app.workers.run_slow(Slow::Pictures, ENCODE, work).await {
            log::warn!("covers stay as they are: {}", error.words());
            return;
        }
    }
    if count > 0 {
        log::info!("{count} covers looked at, to make them smaller");
    }
}

/// A game, or a call on Discord, has the network and the processor for itself. A suspended game does not.
pub fn is_screen_taken(app: &App) -> bool {
    launch::screen_taken(app) || at(&discord::state(app), "/open") == true
}

pub async fn wait_for_screen(app: &App) {
    while is_screen_taken(app) {
        sleep(LOOK_AGAIN).await;
    }
}

#[cfg(test)]
mod tests;
