//! Builds the LaunchBox index when it is missing: later, alone, and never under a game. Spec 03 §2.9.

use std::{thread, time::Duration};

use platform::{files, roots::Roots};
use tokio::{sync::oneshot, time::sleep};

use super::{
    prefetch::{self, is_screen_taken, wait_for_screen},
    sources::launchbox,
};
use crate::{App, foundation::config::Config};

const START: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(1800);
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// The dump, the index being made and the one that is there.
const ROOM: u64 = 700 << 20;

pub async fn run(app: App) {
    if !app.config.builds_media_index {
        return;
    }
    sleep(START).await;
    loop {
        if launchbox::is_ready(&app) {
            return;
        }
        wait_for_screen(&app).await;
        match build(&app).await {
            Ok(games) => {
                log::info!("the LaunchBox index is there: {games} games");
                prefetch::again(&app).await;
                return;
            }
            Err(error) => log::warn!("no LaunchBox index: {error:#}"),
        }
        sleep(RETRY).await;
    }
}

/// On a thread of its own: its low priority must not stay on one that others use.
async fn build(app: &App) -> anyhow::Result<usize> {
    let room = files::disk_space(&app.paths.roots().data)?.free;
    anyhow::ensure!(room >= ROOM, "it needs {} MB of free disk", ROOM >> 20);
    let (told, answer) = oneshot::channel();
    let app = app.clone();
    thread::Builder::new().name("media index".into()).spawn(move || {
        files::lower_priority();
        let _ = told.send(launchbox::build(&app, || goes_on(&app)));
    })?;
    answer.await?
}

/// Waits while somebody plays. Ends with the server.
fn goes_on(app: &App) -> bool {
    while is_screen_taken(app) && !app.stopping.is_cancelled() {
        thread::sleep(LOOK_AGAIN);
    }
    !app.stopping.is_cancelled()
}

/// `gamecore build-media-index`, for the installer. A usable index is kept, unless `--refresh`.
pub fn command(args: &[String]) -> Result<String, String> {
    let is_refresh = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--refresh"] => true,
        _ => return Err("usage: gamecore build-media-index [--refresh]".into()),
    };
    let roots = Roots::find();
    let config = Config::read(&roots.root);
    let app = App::new(roots, config, platform::real());
    if !is_refresh && launchbox::is_ready(&app) {
        return Ok("The LaunchBox index is already there.".into());
    }
    println!("Downloading and indexing the LaunchBox database: a few minutes.");
    let games = launchbox::build(&app, || true).map_err(|error| format!("{error:#}"))?;
    Ok(format!("{games} games in {}", app.paths.media_index().display()))
}

#[cfg(test)]
mod tests;
