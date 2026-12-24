//! Covers, pictures, clips and texts of the games: found, encoded, kept and fetched ahead. Spec 03.

/// A regular expression that is a constant, compiled by the tests.
macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($text).unwrap());
    };
}

mod clips;
mod content;
mod covers;
mod encode;
mod files;
mod game;
mod index_worker;
mod kinds;
mod locks;
mod manifest;
mod matching;
mod picks;
mod prefetch;
mod routes;
mod scrape;
mod sources;
#[cfg(test)]
mod testing;
mod texts;
mod web;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use tokio::sync::OwnedMutexGuard;

use crate::{
    App,
    foundation::{SystemId, paths::Paths},
    server::Task,
};

pub use game::{folder_name, folder_of_system, former_folder_name};
pub use routes::routes;

#[derive(Default)]
pub struct State {
    locks: locks::Locks,
    prefetch: prefetch::Queue,
    screenscraper: sources::screenscraper::Client,
    consoles: sources::screenscraper::Consoles,
    libretro: sources::libretro::Lists,
    genres: sources::thegamesdb::Genres,
    #[cfg(any(test, feature = "fake"))]
    web: web::Pretended,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }

    /// Whoever looks for something about this game waits here for the one before.
    async fn lock(&self, game: &game::Game) -> OwnedMutexGuard<()> {
        let folder = Path::new(&folder_of_system(&game.system)).join(folder_name(&game.name));
        self.locks.lock(&folder).await
    }

    /// The same for a folder of `emu/gamemedia`.
    async fn lock_folder(&self, folder: &Path) -> OwnedMutexGuard<()> {
        let mut names = folder.components().rev();
        let game = names.next();
        let folder: PathBuf = names.next().into_iter().chain(game).collect();
        self.locks.lock(&folder).await
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![
        Task::new("pictures ahead", prefetch::run),
        Task::new("clips", clips::run),
        Task::new("media index", index_worker::run),
    ]
}

/// Fetches what is missing for this system, later and when nobody plays. Called when its list changed. Does
/// not block.
pub fn fetch_ahead(app: &App, system: &SystemId) {
    app.media.prefetch.add([system.clone()]);
}

/// `gamecore build-media-index`: the LaunchBox index.
pub fn build_index_command(args: &[String]) -> ExitCode {
    match index_worker::command(args) {
        Ok(words) => {
            println!("{words}");
            ExitCode::SUCCESS
        }
        Err(words) => {
            eprintln!("build-media-index: {words}");
            ExitCode::FAILURE
        }
    }
}
