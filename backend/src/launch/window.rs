//! The window of a game that has just started, and who is in front: the game or the interface. Spec 05 §1.7.

use std::{sync::Arc, time::Duration};

use platform::{Fullscreen, Present};
use tokio::sync::watch;

use super::sessions::Session;
use crate::{
    App, discord,
    foundation::Event,
    packs::{LaunchPlan, PlanKind},
};

/// The interface stays on the screen, black, until the game has a window. It never waits for longer.
pub const FIRST_WINDOW: Duration = Duration::from_secs(45);
/// A slow program still gets the front, although nobody waits for it any more.
const LATE_WINDOW: Duration = Duration::from_secs(600);
/// What the calls below may take: a window whose program hangs is asked several times.
const LIMIT: Duration = Duration::from_secs(10);

/// Brings the first window to the front, then says `game:presented`, also when none came. The answer turns
/// true when that is over.
pub fn present(app: &App, session: &Arc<Session>) -> watch::Receiver<bool> {
    let (over, shown) = watch::channel(false);
    let (app, session) = (app.clone(), session.clone());
    tokio::spawn(async move {
        let has_window = wait_for_window(&app, &session, FIRST_WINDOW).await;
        // One that ends, or is asked to: there is nothing to hide the interface for, and `game:finished` follows.
        if !app.launch.sessions.is_over(session.run) {
            let event = Event::GamePresented {
                game: session.plan.game.clone(),
                session: session.run,
                window: has_window,
            };
            app.events.send(&event);
        }
        let _ = over.send(true);
        if !has_window && !session.window_wait.is_cancelled() {
            wait_for_window(&app, &session, LATE_WINDOW).await;
        }
    });
    shown
}

/// Which windows are the game's, and whether it is made full screen, as the tile says it.
pub fn fullscreen_of(plan: &LaunchPlan) -> Option<Fullscreen> {
    let tile = plan.fullscreen.as_ref()?;
    Some(Fullscreen { classes: tile.wm_class.clone(), ignore: tile.ignore.clone() })
}

async fn wait_for_window(app: &App, session: &Arc<Session>, limit: Duration) -> bool {
    // A port has no emulator to ask for the full screen.
    let of_port = (session.plan.kind == PlanKind::Port).then(Fullscreen::default);
    let how = Present { fullscreen: fullscreen_of(&session.plan).or(of_port), first_window: limit };
    let (windows, tree) = (app.machine.game_windows.clone(), session.tree.clone());
    let cancel = session.window_wait.clone();
    let shown = app.workers.run("game window", limit + LIMIT, move || windows.present(&*tree, &how, &cancel));
    shown.await.unwrap_or_else(|error| {
        log::warn!("{}: its window was not brought to the front: {}", session.plan.label, error.words());
        false
    })
}

/// Never an error: a game behind the interface can still be reached.
pub async fn raise_game(app: &App, session: &Arc<Session>) -> bool {
    let (windows, tree) = (app.machine.game_windows.clone(), session.tree.clone());
    let how = fullscreen_of(&session.plan).unwrap_or_default();
    let raised = app.workers.run("windows", LIMIT, move || windows.activate(&*tree, &how)).await;
    raised.unwrap_or_else(|error| {
        log::warn!("{}: its window stays behind: {}", session.plan.label, error.words());
        false
    })
}

/// Never an error either: the suspend goes ahead whatever the windows did.
pub async fn raise_interface(app: &App) -> bool {
    let windows = app.machine.game_windows.clone();
    let raised = app.workers.run("windows", LIMIT, move || windows.raise_interface()).await;
    raised.unwrap_or_else(|error| {
        log::warn!("the interface stays behind: {}", error.words());
        false
    })
}

/// `POST /games/interface`: gives the front to whoever has the screen, because Windows sends the pad to the
/// front window. `false`: nobody was moved.
pub async fn give_front(app: &App) -> bool {
    // Discord is over everything, and holds the pad itself.
    if discord::state(app).get("open") == Some(&true.into()) {
        return false;
    }
    match app.launch.sessions.front() {
        Some(session) => raise_game(app, &session).await,
        // The window of the game that is starting must not find the interface over it.
        None if app.launch.sessions.is_claimed() => false,
        None => raise_interface(app).await,
    }
}

/// Before the desktop is shown: suspended windows would cover it, and answer nothing.
pub async fn clear_screen(app: &App) {
    let _alone = app.launch.sessions.moves.lock().await;
    for session in app.launch.sessions.suspended() {
        let (windows, tree) = (app.machine.game_windows.clone(), session.tree.clone());
        if let Err(error) = app.workers.run("windows", LIMIT, move || windows.minimise(&*tree)).await {
            log::warn!("{}: its window stays on the desktop: {}", session.plan.label, error.words());
        }
    }
}

/// `sudo udevadm trigger`: some games only hear of a device that is announced after their start.
pub fn announce_devices(app: &App, session: &Arc<Session>) {
    const TIMES: usize = 3;
    const EVERY: Duration = Duration::from_secs(3);
    let pack = session.plan.pack.as_ref();
    let is_wanted = pack.is_some_and(|pack| {
        !pack.usb.is_empty() || pack.launch.as_ref().is_some_and(|launch| launch.gamepad_trigger)
    });
    if !is_wanted {
        return;
    }
    let (app, session) = (app.clone(), session.clone());
    tokio::spawn(async move {
        for _ in 0..TIMES {
            tokio::time::sleep(EVERY).await;
            if session.over.is_cancelled() {
                return;
            }
            let usb = app.machine.usb.clone();
            if let Err(error) = app.workers.run("usb", LIMIT, move || usb.announce_again()).await {
                log::info!("the devices were not announced again: {}", error.words());
                return;
            }
        }
    });
}
