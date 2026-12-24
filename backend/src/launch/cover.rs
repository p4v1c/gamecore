//! The cover over a game that loads: when it may leave. The shell draws it. Spec 05 §1.5.
//!
//! Nothing here may fail or delay a launch: a cover that cannot be made is no cover, and one that waits for
//! nothing leaves at its ceiling.

mod frame;
mod log_cursor;
#[cfg(test)]
mod tests;

use std::{path::PathBuf, sync::Arc, time::Duration};

use platform::{Fullscreen, Look, Places, Tree};
use regex::Regex;
use tokio::{sync::watch, time::Instant};

use self::{
    frame::{CELLS, Frame, GRID, frame_of, is_black},
    log_cursor::LogCursor,
};
use super::{
    sessions::Session,
    window::{FIRST_WINDOW, fullscreen_of},
};
use crate::{
    App,
    foundation::{Error, Event, GameKey, errors::Result},
    packs::{HandOver, Install, LaunchPlan, Pack, PlanKind, Ready},
    ports,
};

/// Of the whole wait, for a pack that names a signal and no time.
const CEILING: Duration = Duration::from_secs(90);
/// For one that names no signal: its window is waited for, which takes seconds.
const WITHOUT_SIGNAL: Duration = Duration::from_secs(30);
/// A port may prepare its game for minutes.
const PORT: Duration = Duration::from_secs(180);
const HAND_OVER: Duration = Duration::from_secs(15);
const PORT_HAND_OVER: Duration = Duration::from_secs(20);
const FULLSCREEN_AFTER_SIGNAL: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// The black between a loading screen and the game may be short.
const LOOK_OFTEN: Duration = Duration::from_millis(100);
/// To read the logs as they are before the start.
const PREPARE: Duration = Duration::from_secs(2);

enum Signal {
    Line(LogCursor),
    Title(Regex),
    /// Of a window that must exist.
    Window(Vec<String>),
    /// The window filling the screen is all there is to wait for.
    Nothing,
}

pub struct Cover {
    game: GameKey,
    signal: Signal,
    /// Which windows are the game's.
    windows: Fullscreen,
    ceiling: Duration,
    fullscreen: Duration,
    hand_over: HandOver,
    hand_over_limit: Duration,
    /// A frame counts only once the window has been black: before that it is the loader of the port.
    is_black_first: bool,
}

/// Why the cover leaves. The words of `game:ready`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Signal,
    Black,
    Fullscreen,
    Painted,
    Timeout,
    Ended,
    Failed,
}

impl Reason {
    fn word(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::Black => "black",
            Self::Fullscreen => "fullscreen",
            Self::Painted => "painted",
            Self::Timeout => "timeout",
            Self::Ended => "ended",
            Self::Failed => "failed",
        }
    }
}

/// Just before the start: notes what the logs hold, and asks the shell for the cover. `None`: no cover.
pub async fn announce(app: &App, plan: &LaunchPlan) -> Option<Cover> {
    if plan.kind == PlanKind::Settings || (plan.pack.is_none() && plan.kind != PlanKind::Port) {
        return None;
    }
    let (of_worker, plan) = (app.clone(), plan.clone());
    let made = app.workers.run("cover", PREPARE, move || {
        if let Err(error) = of_worker.machine.game_windows.park_pointer() {
            log::debug!("the pointer stays where it is: {error}");
        }
        Cover::new(&of_worker, &plan)
    });
    let cover = made.await.inspect_err(|error| log::warn!("no cover: {}", error.words())).ok()?;
    // The shell gives a cover up after this time: not before the interface under it could hide.
    let timeout_s = cover.ceiling.max(FIRST_WINDOW).as_secs_f64();
    app.events.send(&Event::GameLoading { game: cover.game.clone(), timeout_s });
    Some(cover)
}

/// The folders the words of a pack stand for.
pub fn places(app: &App, pack: &Pack) -> Places {
    let roots = app.paths.roots();
    let app_ids = match &pack.install {
        Some(Install::Flatpak { app_ids }) => app_ids.clone(),
        _ => Vec::new(),
    };
    Places { root: roots.root.clone(), data: roots.data.clone(), home: roots.home.clone(), app_ids }
}

impl Cover {
    /// The start failed.
    pub fn drop_now(&self, app: &App) {
        leave(app, &self.game, Reason::Failed);
    }

    fn new(app: &App, plan: &LaunchPlan) -> Result<Self> {
        let launch = plan.pack.as_ref().and_then(|pack| pack.launch.as_ref());
        let is_port = plan.kind == PlanKind::Port;
        // A port runs without the emulator, whatever its console says.
        let of_pack = launch.filter(|_| !is_port);
        let fullscreen = of_pack.and_then(|launch| launch.fullscreen.as_ref());
        let declared = match &plan.port {
            Some(port) => ports::ready(app, port),
            None => of_pack.and_then(|launch| launch.ready.clone()),
        };
        let has_ready = declared.is_some();
        let ready = declared.unwrap_or_default();

        let seconds =
            |number: Option<u32>| number.filter(|it| *it > 0).map(|it| Duration::from_secs(it.into()));
        let ceiling = match (is_port, has_ready) {
            (true, _) => seconds(ready.timeout_sec).unwrap_or(PORT),
            (_, true) => seconds(ready.timeout_sec).unwrap_or(CEILING),
            _ => seconds(fullscreen.and_then(|full| full.timeout_sec)).unwrap_or(WITHOUT_SIGNAL),
        };
        let mut windows = fullscreen_of(plan).unwrap_or_default();
        windows.classes.extend(fullscreen.iter().flat_map(|full| full.wm_class.clone()));
        let hand_over_limit = if is_port { PORT_HAND_OVER } else { HAND_OVER };
        Ok(Self {
            game: plan.game.clone(),
            windows,
            ceiling,
            fullscreen: FULLSCREEN_AFTER_SIGNAL,
            hand_over: ready.hand_over.unwrap_or(HandOver::Painted),
            hand_over_limit: seconds(ready.hand_over_sec).unwrap_or(hand_over_limit),
            is_black_first: is_port && ready.hand_over.is_none(),
            signal: signal(app, plan, ready)?,
        })
    }
}

/// A pattern that cannot be read is an error, so no cover: it would stay until its ceiling.
fn signal(app: &App, plan: &LaunchPlan, ready: Ready) -> Result<Signal> {
    let read = |pattern: Option<String>| Regex::new(pattern.as_deref().unwrap_or_default());
    if let Some(log) = ready.log {
        let path = match &plan.pack {
            Some(pack) if plan.kind != PlanKind::Port => {
                PathBuf::from(app.machine.programs.expand(&log, &places(app, pack)))
            }
            // The header of a port has been read with its folders.
            _ => PathBuf::from(log),
        };
        return Ok(Signal::Line(LogCursor::new(path, read(ready.pattern)?)));
    }
    if ready.title.is_some() {
        return Ok(Signal::Title(read(ready.title)?));
    }
    Ok(if ready.wm_class.is_empty() { Signal::Nothing } else { Signal::Window(ready.wm_class) })
}

fn leave(app: &App, game: &GameKey, reason: Reason) {
    log::info!("{}: the cover leaves: {}", game.game_key, reason.word());
    app.events.send(&Event::GameReady { game: game.clone(), reason: reason.word().to_owned() });
}

/// Waits for the game to draw, then says that the cover may leave. `shown`: whether the window's own task has
/// ended, for the interface must be hidden first.
pub async fn follow(app: App, cover: Cover, session: Arc<Session>, mut shown: watch::Receiver<bool>) {
    let game = cover.game.clone();
    let mut watching = Watching { app: &app, session: &session, cover };
    let reason = watching.wait().await;
    if reason != Reason::Ended {
        // A window that hangs holds its task.
        let _ = tokio::time::timeout(FIRST_WINDOW, shown.wait_for(|is_over| *is_over)).await;
    }
    let windows = app.machine.game_windows.clone();
    let released = app.workers.run("cover", PREPARE, move || {
        windows.release_grabs();
        Ok::<_, Error>(())
    });
    if let Err(error) = released.await {
        log::warn!("the game's window was not given back: {}", error.words());
    }
    leave(&app, &game, reason);
}

struct Watching<'a> {
    app: &'a App,
    session: &'a Arc<Session>,
    cover: Cover,
}

impl Watching<'_> {
    fn has_ended(&self) -> bool {
        self.session.over.is_cancelled() || !self.app.launch.sessions.is_front(self.session.run)
    }

    /// `Unreadable` also when nothing was said by `end`: a window is read for as long as its program hangs.
    async fn look<T: Send + 'static>(
        &self,
        end: Instant,
        see: impl FnOnce(&dyn platform::GameWindows, &dyn Tree, &Fullscreen) -> Look<T> + Send + 'static,
    ) -> Look<T> {
        let windows = self.app.machine.game_windows.clone();
        let (tree, how) = (self.session.tree.clone(), self.cover.windows.clone());
        let left = end.saturating_duration_since(Instant::now());
        let seen = self.app.workers.run("cover", left, move || Ok::<_, Error>(see(&*windows, &*tree, &how)));
        seen.await.unwrap_or(Look::Unreadable)
    }

    async fn wait(&mut self) -> Reason {
        let end = Instant::now() + self.cover.ceiling;
        if matches!(self.cover.signal, Signal::Nothing) {
            let reason = self.until_fullscreen(Reason::Fullscreen, end).await;
            return self.until_painted(reason).await;
        }
        while !self.has_signal(end).await {
            if self.has_ended() {
                return Reason::Ended;
            }
            if Instant::now() >= end {
                return Reason::Timeout;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        let reason = self.until_black().await;
        let reason = self.until_fullscreen(reason, Instant::now() + self.cover.fullscreen).await;
        self.until_painted(reason).await
    }

    async fn has_signal(&mut self, end: Instant) -> bool {
        match &mut self.cover.signal {
            Signal::Line(_) => {
                // Lent to the worker. One that hangs keeps it: the ceiling ends the wait.
                let Signal::Line(mut cursor) = std::mem::replace(&mut self.cover.signal, Signal::Nothing)
                else {
                    return false;
                };
                let left = end.saturating_duration_since(Instant::now());
                let read = self.app.workers.run("cover", left, move || {
                    let found = cursor.has_line();
                    Ok::<_, Error>((found, cursor))
                });
                let Ok((found, cursor)) = read.await else { return false };
                self.cover.signal = Signal::Line(cursor);
                found
            }
            Signal::Title(wanted) => {
                let wanted = wanted.clone();
                let titles = self.look(end, |windows, tree, how| windows.titles(tree, how)).await;
                matches!(titles, Look::Got(titles) if titles.iter().any(|title| wanted.is_match(title)))
            }
            Signal::Window(classes) => {
                let named = Fullscreen { classes: classes.clone(), ..self.cover.windows.clone() };
                let found = self.look(end, move |windows, tree, _| windows.has_window(tree, &named)).await;
                found == Look::Got(true)
            }
            Signal::Nothing => false,
        }
    }

    /// Some emulators show their own loading screen, then black, then the game.
    async fn until_black(&self) -> Reason {
        if self.cover.hand_over != HandOver::Black {
            return Reason::Signal;
        }
        let end = Instant::now() + self.cover.hand_over_limit;
        let (width, height) = GRID;
        while Instant::now() < end {
            if self.has_ended() {
                return Reason::Ended;
            }
            match self.look(end, move |windows, tree, how| windows.grab(tree, how, width, height)).await {
                Look::Got(picture) if is_black(&picture) => return Reason::Black,
                Look::Unreadable => break,
                Look::Got(_) | Look::NotYet => tokio::time::sleep(LOOK_OFTEN).await,
            }
        }
        Reason::Signal
    }

    /// Or the cover would leave on a small window about to grow.
    async fn until_fullscreen(&self, reason: Reason, end: Instant) -> Reason {
        while reason != Reason::Ended && Instant::now() < end {
            if self.has_ended() {
                return Reason::Ended;
            }
            match self.look(end, |windows, tree, how| windows.covers_screen(tree, how)).await {
                Look::Got(true) | Look::Unreadable => break,
                Look::Got(false) | Look::NotYet => tokio::time::sleep(LOOK_OFTEN).await,
            }
        }
        reason
    }

    /// Until the game draws at the size its window has now.
    async fn until_painted(&self, reason: Reason) -> Reason {
        if reason == Reason::Ended || self.cover.hand_over != HandOver::Painted {
            return reason;
        }
        let end = Instant::now() + self.cover.hand_over_limit;
        let (width, height) = CELLS;
        let mut is_waiting_for_black = self.cover.is_black_first;
        while Instant::now() < end {
            if self.has_ended() {
                return Reason::Ended;
            }
            match self.look(end, move |windows, tree, how| windows.grab(tree, how, width, height)).await {
                Look::Unreadable => break,
                Look::NotYet => {}
                Look::Got(picture) => match frame_of(&picture) {
                    Frame::Painted if !is_waiting_for_black => return Reason::Painted,
                    Frame::Black => is_waiting_for_black = false,
                    Frame::Painted | Frame::Unpainted => {}
                },
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        reason
    }
}
