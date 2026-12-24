//! The mode of the TV, a change that goes back by itself, and the size of the interface. Spec 08 §1.8.
//!
//! The way back is kept here and not in the page: a mode the TV refuses is a black screen, and the page is
//! what disappears behind it.

mod routes;
#[cfg(test)]
mod tests;

use std::time::Duration;

use axum::http::StatusCode;
use platform::{DisplayMode, DisplayState};
use serde::{Deserialize, Serialize};
use tokio::{sync::Mutex, task::AbortHandle};

use crate::{
    App,
    foundation::{
        errors::{Error, Result},
        json_store::{JsonStore, Loaded},
        paths::Paths,
    },
    launch::{self, SessionView},
    server::Task,
};

pub use routes::routes;

/// Time to read a sentence and to find a button on a pad.
pub const REVERT_AFTER: Duration = Duration::from_secs(12);
/// Two programs of 5 s at most, one after the other.
const LIMIT: Duration = Duration::from_secs(12);
/// Every one is a size the themes were looked at.
pub const SCALES: [f64; 4] = [0.9, 1.0, 1.25, 1.5];
const NO_SCREEN: &str = "GameCore sees no screen right now.";

pub struct State {
    /// The one lock of a change, its confirmation and its way back.
    pending: Mutex<Option<Pending>>,
    /// The session of Linux reads this file when it starts.
    confirmed: JsonStore<Confirmed>,
    scale: JsonStore<Scale>,
}

/// A mode on the screen that nobody has confirmed yet.
struct Pending {
    output: String,
    mode: DisplayMode,
    way_back: DisplayMode,
    timer: AbortHandle,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Confirmed {
    width: u32,
    height: u32,
    rate: f64,
    #[serde(default)]
    output: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Scale {
    scale: f64,
}

impl Default for Scale {
    fn default() -> Self {
        Self { scale: 1.0 }
    }
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        let only_listed = |scale: &mut Scale| {
            if !SCALES.contains(&scale.scale) {
                *scale = Scale::default();
            }
        };
        Self {
            pending: Mutex::default(),
            confirmed: JsonStore::new(paths.config_file("display.json"), |_| {}),
            scale: JsonStore::new(paths.config_file("ui-scale.json"), only_listed),
        }
    }
}

pub fn background() -> Vec<Task> {
    Vec::new()
}

/// `None`: no screen, or a system that does not say. The page then shows no mode.
pub async fn state(app: &App) -> Option<DisplayState> {
    read(app).await.unwrap_or_else(|error| {
        log::warn!("the display cannot be read: {}", error.words());
        None
    })
}

pub async fn is_pending(app: &App) -> bool {
    app.settings.display.pending.lock().await.is_some()
}

/// Gives whether the screen changed: false when it is on that mode already.
pub async fn change(app: &App, width: u32, height: u32, rate: f64) -> Result<bool> {
    change_for(app, &Confirmed { width, height, rate, output: String::new() }, REVERT_AFTER).await
}

async fn change_for(app: &App, wanted: &Confirmed, revert_after: Duration) -> Result<bool> {
    refuse_under_a_game(&launch::session(app))?;
    let mut pending = app.settings.display.pending.lock().await;
    let state = read(app).await?.ok_or_else(|| Error::unavailable(NO_SCREEN))?;
    let current = state.current.ok_or_else(|| Error::unavailable(NO_SCREEN))?;
    // The tools take any size: one the screen never offered is a black screen.
    let mode = state.modes.into_iter().find(|mode| wanted.is(mode));
    let mode = mode.ok_or_else(|| Error::bad_request("This screen does not offer that mode."))?;
    if wanted.is(&current) {
        return Ok(false);
    }
    let outcome = apply(app, &state.output, &mode, false).await;
    if outcome.as_ref().is_err_and(|error| !may_have_passed(error)) {
        // The change before this one keeps its way back and its timer.
        return outcome.map(|()| true).map_err(refusal);
    }
    let way_back = match pending.take() {
        Some(before) => {
            before.timer.abort();
            before.way_back
        }
        None => current,
    };
    let timer = tokio::spawn(go_back_after(app.clone(), revert_after)).abort_handle();
    *pending = Some(Pending { output: state.output, mode, way_back, timer });
    outcome.map(|()| true).map_err(refusal)
}

/// The end of this wait means that nobody could answer. Every other end of the change stops it, also while it
/// waits for the lock.
async fn go_back_after(app: App, delay: Duration) {
    tokio::time::sleep(delay).await;
    let mut pending = app.settings.display.pending.lock().await;
    if let Some(change) = pending.take() {
        log::warn!("nobody confirmed the mode of the screen: the one before comes back");
        if let Err(error) = apply(&app, &change.output, &change.way_back, false).await {
            log::error!("the mode before did not come back: {}", error.words());
        }
    }
}

/// Keeps the mode. False: nothing waited for it, which a second press is.
pub async fn confirm(app: &App) -> Result<bool> {
    let mut pending = app.settings.display.pending.lock().await;
    let Some(change) = pending.take() else { return Ok(false) };
    change.timer.abort();
    let confirmed = Confirmed {
        width: change.mode.width,
        height: change.mode.height,
        rate: change.mode.rate,
        output: change.output.clone(),
    };
    let of_store = app.clone();
    let write = move || {
        of_store.settings.display.confirmed.change(|kept| {
            *kept = confirmed;
            Ok(())
        })
    };
    if let Err(error) = app.workers.run("files", LIMIT, write).await {
        log::error!("the confirmed mode is on, and is not written: {}", error.words());
    }
    if let Err(error) = apply(app, &change.output, &change.mode, true).await {
        log::warn!("the mode is on, and may not be there after a restart: {}", error.words());
    }
    Ok(true)
}

/// Goes back at once. False: nothing to go back from. After a failure the timer tries again.
pub async fn revert(app: &App) -> Result<bool> {
    let mut pending = app.settings.display.pending.lock().await;
    let Some(change) = &*pending else { return Ok(false) };
    apply(app, &change.output, &change.way_back, false).await.map_err(refusal)?;
    change.timer.abort();
    *pending = None;
    Ok(true)
}

/// After a wake: a TV that was off can come back in another mode than the confirmed one. Without a way back,
/// the player has confirmed it already. Never an error: the wake goes on.
pub async fn restore_confirmed(app: &App) {
    match put_confirmed_back(app).await {
        Ok(false) => {}
        Ok(true) => log::info!("the confirmed mode of the screen is back after the wake"),
        Err(error) => log::warn!("the confirmed mode is not back after the wake: {}", error.words()),
    }
}

async fn put_confirmed_back(app: &App) -> Result<bool> {
    let pending = app.settings.display.pending.lock().await;
    if pending.is_some() || refuse_under_a_game(&launch::session(app)).is_err() {
        return Ok(false);
    }
    let of_store = app.clone();
    let load = move || Ok::<_, Error>(of_store.settings.display.confirmed.load());
    let Loaded::Good(confirmed) = app.workers.run("files", LIMIT, load).await? else { return Ok(false) };
    let Some(state) = read(app).await? else { return Ok(false) };
    let Some(mode) = mode_to_restore(&confirmed, &state) else { return Ok(false) };
    apply(app, &state.output, mode, false).await?;
    Ok(true)
}

/// `None`: another screen, a mode it does not offer, or the one it is on.
fn mode_to_restore<'a>(confirmed: &Confirmed, state: &'a DisplayState) -> Option<&'a DisplayMode> {
    let is_same_screen = confirmed.output.is_empty() || confirmed.output == state.output;
    let is_elsewhere = state.current.as_ref().is_some_and(|current| !confirmed.is(current));
    (is_same_screen && is_elsewhere).then(|| state.modes.iter().find(|mode| confirmed.is(mode)))?
}

impl Confirmed {
    fn is(&self, mode: &DisplayMode) -> bool {
        (self.width, self.height) == (mode.width, mode.height) && (self.rate - mode.rate).abs() < 0.01
    }
}

/// Also under a suspended one: an emulator dies when the mode changes.
fn refuse_under_a_game(session: &SessionView) -> Result<()> {
    if session.front.is_none() && session.background.is_empty() {
        return Ok(());
    }
    Err(Error::conflict("A game is running. Close it before changing the display mode."))
}

async fn read(app: &App) -> Result<Option<DisplayState>> {
    let display = app.machine.display_modes.clone();
    app.workers.run("display", LIMIT, move || display.state()).await
}

async fn apply(app: &App, output: &str, mode: &DisplayMode, keep: bool) -> Result<()> {
    let display = app.machine.display_modes.clone();
    let (output, mode) = (output.to_owned(), mode.clone());
    app.workers.run("display", LIMIT, move || display.apply(&output, &mode, keep)).await
}

/// An order that took too long is not a refusal: the mode may be on, or come a moment later.
fn may_have_passed(error: &Error) -> bool {
    match error {
        Error::Refused { status, .. } => *status == StatusCode::GATEWAY_TIMEOUT,
        Error::Failed(cause) => matches!(cause.downcast_ref(), Some(platform::Error::TimedOut)),
    }
}

/// The reason is for the player, who has just asked.
fn refusal(error: Error) -> Error {
    match error {
        Error::Failed(_) => Error::refused(StatusCode::INTERNAL_SERVER_ERROR, error.words()),
        refused => refused,
    }
}

pub async fn scale(app: &App) -> Result<f64> {
    let of_store = app.clone();
    let read = move || Ok::<_, Error>(of_store.settings.display.scale.read().scale);
    app.workers.run("files", LIMIT, read).await
}

/// The page zooms itself: nothing changes on the screen, so nothing goes back.
pub async fn set_scale(app: &App, scale: f64) -> Result<()> {
    if !SCALES.contains(&scale) {
        let listed: Vec<_> = SCALES.iter().map(|scale| format!("{} %", scale * 100.0)).collect();
        return Err(Error::bad_request(format!("Scale must be one of {}.", listed.join(", "))));
    }
    let of_store = app.clone();
    let write = move || {
        of_store.settings.display.scale.change(|kept| {
            kept.scale = scale;
            Ok(())
        })
    };
    app.workers.run("files", LIMIT, write).await
}
