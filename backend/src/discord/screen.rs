//! Who has the screen: Discord, or what is under it. One move at a time.

use std::{
    sync::{
        Arc, Mutex as BlockingMutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use platform::{Fullscreen, Tree};
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, oneshot},
    time::timeout,
};

use super::{
    switches::{self, Known},
    under,
    window::Window,
};
use crate::{
    App,
    foundation::{Error, Event, RunId, errors::Result},
    launch,
};

/// From the order to a window. Past it something is wrong, and the interface must not go on ignoring the pad
/// for a window that never came.
pub const SHOW: Duration = Duration::from_secs(20);
/// To save the sign-in.
pub const QUIT: Duration = Duration::from_secs(3);
/// A window whose program hangs is asked several times.
const RAISE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Screen {
    is_open: AtomicBool,
    stage: Mutex<Stage>,
    /// Its program, from its start to its end. Beside the stage, which is held for seconds while it opens or
    /// hides: taken for the interface meanwhile, a muted Discord would be heard at full level.
    program: BlockingMutex<Option<Arc<dyn Tree>>>,
}

#[derive(Default)]
struct Stage {
    window: Option<Arc<Window>>,
    /// What was frozen to make room.
    under: Option<RunId>,
    /// Who waits for the window to come.
    opening: Option<oneshot::Sender<Opening>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// The window is up, or the player did not want it any more.
    Over,
    /// The program ended first.
    Died,
}

impl Screen {
    pub fn is_open(&self) -> bool {
        self.is_open.load(Ordering::SeqCst)
    }

    pub fn is_its_process(&self, pid: u32) -> bool {
        let program = self.program.lock().unwrap_or_else(PoisonError::into_inner).clone();
        program.is_some_and(|tree| tree.process_ids().contains(&pid))
    }

    fn set_program(&self, tree: Option<Arc<dyn Tree>>) {
        *self.program.lock().unwrap_or_else(PoisonError::into_inner) = tree;
    }
}

pub fn state(app: &App) -> Value {
    let Known { enabled, signed_in } = app.discord.switches.known();
    json!({"enabled": enabled, "signed_in": signed_in, "open": app.discord.screen.is_open()})
}

fn announce(app: &App) {
    app.events.send(&Event::DiscordState(state(app)));
}

fn set_open(app: &App, is_open: bool) {
    app.discord.screen.is_open.store(is_open, Ordering::SeqCst);
    announce(app);
}

/// Puts Discord on the screen, over what is there. Answers once its window is up, or after `patience`.
pub async fn show(app: &App, patience: Duration) -> Result<Value> {
    let screen = &app.discord.screen;
    let mut settled = {
        let mut stage = screen.stage.lock().await;
        if screen.is_open() {
            return Ok(state(app));
        }
        if !switches::read(app).await.enabled {
            return Err(Error::conflict("Discord is turned off in Settings"));
        }
        // One screen, one pad: not beside a game that starts, nor while the PC goes to sleep.
        launch::check_free(app)?;
        let (over, settled) = oneshot::channel();
        stage.opening = Some(over);
        // Said before the game stops covering the interface, which would answer the pad in between.
        set_open(app, true);
        if let Err(error) = open(app, &mut stage).await {
            leave(app, &mut stage, true).await;
            return Err(error);
        }
        settled
    };
    let opening = match timeout(patience, &mut settled).await {
        Ok(opening) => opening,
        Err(_) => {
            let mut stage = screen.stage.lock().await;
            match settled.try_recv() {
                // In the last instant.
                Ok(opening) => Ok(opening),
                Err(_) => {
                    log::error!("Discord has no window after {patience:?}");
                    // Ended, not hidden: stuck once, it would be stuck the next time too.
                    leave(app, &mut stage, true).await;
                    end(app, &mut stage, QUIT).await;
                    Ok(Opening::Died)
                }
            }
        }
    };
    match opening {
        Ok(Opening::Died) => Err(Error::unavailable("Discord did not open")),
        _ => Ok(state(app)),
    }
}

async fn open(app: &App, stage: &mut Stage) -> Result<()> {
    stage.under = under::suspend(app).await?;
    let window = match &stage.window {
        Some(window) if window.is_alive(app).await => window.clone(),
        _ => {
            let window = Window::start(app).await?;
            app.discord.screen.set_program(Some(window.tree.clone()));
            stage.window.insert(window).clone()
        }
    };
    window.show().await;
    Ok(())
}

/// Takes Discord off the screen. `gives_back`: the game under it returns; otherwise it stays suspended, and
/// the player is in the interface.
async fn leave(app: &App, stage: &mut Stage, gives_back: bool) {
    if let Some(run) = stage.under.take()
        && gives_back
    {
        under::give_back(app, run).await;
    }
    if under::front(app).is_none() {
        // Windows leaves the pad to a window that hides itself: the interface was on the screen and answered
        // nothing.
        let windows = app.machine.game_windows.clone();
        if let Err(error) = app.workers.run("windows", RAISE, move || windows.raise_interface()).await {
            log::warn!("the interface stays behind Discord: {}", error.words());
        }
    }
    // After what is under it is in front: something else would flash in between.
    if let Some(window) = &stage.window {
        window.hide().await;
    }
    set_open(app, false);
    settle(stage);
}

/// The window is up, or not wanted any more.
fn settle(stage: &mut Stage) {
    if let Some(opening) = stage.opening.take() {
        // Who asked may not wait any more.
        let _ = opening.send(Opening::Over);
    }
}

async fn end(app: &App, stage: &mut Stage, patience: Duration) {
    if let Some(window) = stage.window.take() {
        window.end(app, patience).await;
        app.discord.screen.set_program(None);
    }
}

/// Its program goes on, and a call with it.
pub async fn hide(app: &App, gives_back: bool) {
    let screen = &app.discord.screen;
    let mut stage = screen.stage.lock().await;
    if screen.is_open() {
        leave(app, &mut stage, gives_back).await;
    }
}

pub async fn close(app: &App, gives_back: bool, patience: Duration) {
    let screen = &app.discord.screen;
    // Held to the end: a second program must not start on the profile this one is saving.
    let mut stage = screen.stage.lock().await;
    if screen.is_open() {
        leave(app, &mut stage, gives_back).await;
    }
    end(app, &mut stage, patience).await;
}

pub async fn toggle(app: &App) -> Result<()> {
    if app.discord.screen.is_open() {
        hide(app, true).await;
    } else if switches::read(app).await.enabled {
        show(app, SHOW).await?;
    }
    Ok(())
}

/// Off ends the program. The sign-in is kept.
pub async fn set_enabled(app: &App, is_enabled: bool) -> Result<Value> {
    switches::change(app, move |file| file.enabled = is_enabled).await?;
    if !is_enabled {
        close(app, true, QUIT).await;
    }
    announce(app);
    Ok(state(app))
}

/// What the window says.
pub async fn heard(app: &App, window: &Arc<Window>, said: &str) {
    match said {
        "shown" => {
            if app.discord.screen.is_open() {
                raise(app, window).await;
            }
            settle(&mut *app.discord.screen.stage.lock().await);
        }
        // Its own page heard Options + Share held, or its close button was pressed.
        "close" => hide(app, false).await,
        "account in" | "account out" => remember_account(app, said == "account in").await,
        _ => {}
    }
}

/// Windows leaves a window that a background program opens behind the game.
async fn raise(app: &App, window: &Window) {
    let (windows, tree) = (app.machine.game_windows.clone(), window.tree.clone());
    if let Err(error) =
        app.workers.run("windows", RAISE, move || windows.activate(&*tree, &Fullscreen::default())).await
    {
        log::warn!("Discord stays behind: {}", error.words());
    }
}

/// A full disk is only said: this is heard by who also hears the way out.
async fn remember_account(app: &App, signed_in: bool) {
    if app.discord.switches.known().signed_in == signed_in {
        return;
    }
    match switches::change(app, move |file| file.signed_in = signed_in).await {
        Ok(()) => announce(app),
        Err(error) => log::error!("the sign-in to Discord is not remembered: {}", error.words()),
    }
}

/// The program has ended by itself, or it cannot be heard any more.
pub async fn gone(app: &App, window: &Arc<Window>) {
    let screen = &app.discord.screen;
    let mut stage = screen.stage.lock().await;
    if !stage.window.as_ref().is_some_and(|ours| Arc::ptr_eq(ours, window)) {
        return;
    }
    // Who waits for the window hears of it once the screen is given back.
    let opening = stage.opening.take();
    if screen.is_open() {
        log::warn!("Discord has ended by itself");
        leave(app, &mut stage, true).await;
    }
    if let Some(opening) = opening {
        let _ = opening.send(Opening::Died);
    }
    // What it started may live on, and hold the profile the next one needs.
    end(app, &mut stage, QUIT).await;
}
