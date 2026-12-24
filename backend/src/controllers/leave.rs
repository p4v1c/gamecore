//! What GameCore does when a player makes a gesture. Nothing here ever ends a game. Spec 06 §1.4.

use std::time::Duration;

use super::gestures::Gesture;
use crate::{
    App, discord,
    foundation::{Error, Event, RunId},
    launch::{self, SessionRow, Why},
    packs, power,
};

/// In the command of the tile of the pad browser.
const BROWSER: &str = "--gamecore-browser";
/// The browser saves its sign-ins, then closes itself.
const BROWSER_CLOSES: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// The session of GameCore is only told.
const DESKTOP: Duration = Duration::from_secs(12);
/// Reads the grid.
const GRID: Duration = Duration::from_secs(3);

pub async fn answer(app: App, gesture: Gesture) {
    // One at a time: a second pair must find what the first has done.
    let _alone = app.controllers.answering.lock().await;
    match gesture {
        Gesture::GuideTwice { is_from_game } => leave(&app, "guide", is_from_game).await,
        Gesture::StartSelect => leave(&app, "start+select", false).await,
        Gesture::GuideHeld => {
            if let Err(error) = discord::toggle(&app).await {
                log::warn!("Discord does not open or close: {}", error.words());
            }
        }
    }
}

/// Gives the screen back to the interface.
///
/// `is_from_game`: a game had the screen when the gesture began. The interface sees the same presses and may
/// have suspended it since; the answer is then still "you left a game", not the menu of the home screen.
async fn leave(app: &App, gesture: &'static str, mut is_from_game: bool) {
    let is_chord = gesture == "start+select";
    if power::is_on_desktop(app) && launch::session(app).front.is_none() {
        log::info!("{gesture}: back from the desktop");
        let power = app.machine.power.clone();
        if let Err(error) = app.workers.run("the desktop", DESKTOP, move || power.leave_desktop()).await {
            log::warn!("the desktop does not close: {}", error.words());
        }
        return;
    }
    if discord::state(app).get("open") == Some(&true.into()) {
        // The game under it is suspended already, and stays so.
        discord::hide(app).await;
        is_from_game = true;
    } else if is_chord {
        // Without a game these are two ordinary buttons of the interface.
        let Some(front) = launch::session(app).front else { return };
        if is_browser(app, &front).await {
            return let_browser_close(app, front.session).await;
        }
    }
    let action = if launch::session(app).front.is_some() {
        match launch::suspend(app).await {
            Ok(()) => "backgrounded",
            Err(error) => {
                // Ending it instead could reach a suspended game: the usual reason is that the one in front
                // has just closed.
                log::warn!("the game is not suspended, and is left as it is: {}", error.words());
                "failed"
            }
        }
    } else if is_from_game {
        "backgrounded"
    } else {
        "home"
    };
    log::info!("{gesture}: {action}");
    app.events.send(&Event::PadGuide { action, gesture });
}

async fn is_browser(app: &App, front: &SessionRow) -> bool {
    let (of_work, id) = (app.clone(), front.game.system_id.clone());
    let work = move || {
        let is_it = |tile: &packs::Tile| tile.id == id && tile.args.contains(BROWSER);
        Ok::<_, Error>(packs::tiles(&of_work)?.iter().any(is_it))
    };
    app.workers.run("the grid", GRID, work).await.unwrap_or(false)
}

/// Suspended while it closes, it would be a session that can only end. It is ended here only when it does
/// not manage by itself.
async fn let_browser_close(app: &App, browser: RunId) {
    let closed = tokio::time::timeout(BROWSER_CLOSES, async {
        while launch::session(app).front.is_some_and(|front| front.session == browser) {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    });
    if closed.await.is_err() {
        log::warn!("the browser did not close itself, it is ended");
        if let Err(error) = launch::end(app, browser, Why::Closed).await {
            log::warn!("the browser does not end: {}", error.words());
        }
    }
}
