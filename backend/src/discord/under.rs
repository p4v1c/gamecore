//! The game under Discord: frozen to make room, and given back.

use crate::{
    App,
    foundation::{RunId, errors::Result},
    launch,
};

pub fn front(app: &App) -> Option<RunId> {
    launch::session(app).front.map(|game| game.session)
}

/// Freezes what has the screen. `None`: nothing had it.
pub async fn suspend(app: &App) -> Result<Option<RunId>> {
    let Some(run) = front(app) else { return Ok(None) };
    match launch::suspend(app).await {
        Ok(()) => Ok(Some(run)),
        // It ended by itself meanwhile: the screen is free.
        Err(_) if !launch::screen_taken(app) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Brings that one back, and no other: closing Discord is not a request to play what was suspended before.
/// Nothing when it has ended, or when something else took the screen.
pub async fn give_back(app: &App, run: RunId) {
    if front(app).is_some() {
        return;
    }
    // `resume` brings back the one suspended last. That is this one if it is still there: since then Discord
    // had the screen, and only what has the screen can be suspended.
    if !launch::session(app).background.iter().any(|game| game.session == run) {
        return;
    }
    if let Err(error) = launch::resume(app).await {
        log::warn!("the game under Discord does not come back: {}", error.words());
    }
}
