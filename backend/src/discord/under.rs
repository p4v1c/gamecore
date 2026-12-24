//! The game under Discord: frozen to make room, and given back.

use crate::{
    App,
    foundation::{Error, RunId, errors::Result},
    launch,
};

/// Why Discord may not open now: one screen, one pad.
pub fn refusal(app: &App) -> Option<Error> {
    (launch::screen_taken(app) && front(app).is_none()).then(|| Error::conflict("A game is still starting"))
}

pub fn front(app: &App) -> Option<RunId> {
    #[cfg(test)]
    if let Some(front) = app.discord.stand_in.front() {
        return front;
    }
    launch::session(app).front.map(|game| game.session)
}

/// Freezes what has the screen. `None`: nothing had it.
pub async fn suspend(app: &App) -> Result<Option<RunId>> {
    let Some(run) = front(app) else { return Ok(None) };
    #[cfg(test)]
    if app.discord.stand_in.suspend(run, super::is_open(app)) {
        return Ok(Some(run));
    }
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
    #[cfg(test)]
    if app.discord.stand_in.resume(run) {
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

/// Games of a test: which there are, and the one on the screen.
// ponytail: `launch` answers "not ready" on this branch; with it merged, the tests can start a real plan.
#[cfg(test)]
#[derive(Default)]
pub struct StandIn(std::sync::Mutex<Option<Games>>);

#[cfg(test)]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Games {
    pub front: Option<RunId>,
    pub behind: Vec<RunId>,
    /// Whether Discord was said to be open when the game was frozen.
    pub was_announced: Option<bool>,
}

#[cfg(test)]
impl StandIn {
    pub fn set(&self, games: Games) {
        *self.0.lock().unwrap() = Some(games);
    }

    pub fn games(&self) -> Games {
        self.0.lock().unwrap().clone().unwrap()
    }

    fn front(&self) -> Option<Option<RunId>> {
        self.0.lock().unwrap().as_ref().map(|games| games.front)
    }

    fn suspend(&self, run: RunId, is_announced: bool) -> bool {
        let mut games = self.0.lock().unwrap();
        let Some(games) = games.as_mut() else { return false };
        games.front = None;
        games.behind.push(run);
        games.was_announced = Some(is_announced);
        true
    }

    fn resume(&self, run: RunId) -> bool {
        let mut games = self.0.lock().unwrap();
        let Some(games) = games.as_mut() else { return false };
        if games.behind.contains(&run) {
            games.behind.retain(|one| *one != run);
            games.front = Some(run);
        }
        true
    }
}
