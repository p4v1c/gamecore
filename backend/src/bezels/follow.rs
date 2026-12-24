//! A bezel for as long as its game has the screen. Spec 05 §1.12.
//!
//! The picture is drawn by the shell. Here is decided what it shows and when, from what the game's window
//! does and from which session is in front.

use std::{sync::Arc, time::Duration};

use platform::{BezelEnd, BezelEvent, BezelWatch, BezelWindow, Cancel, Rect};
use serde_json::{Value, json};
use tokio::{sync::mpsc, time::sleep};

use super::{
    cascade::{Level, Shelf},
    drawn::{self, agreed, lit_part},
    hole::Hole,
    lock,
    placed::{Declared, Placed, place},
};
use crate::{
    App,
    foundation::{Error, PackId, RunId, SystemId, errors::Result, events::Event, text},
    launch::{self, SessionKind, SessionRow},
    packs,
};

/// How soon a suspend or an end is seen.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// Many emulators show a first window that is not the game's.
const FIRST_LOOK: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(2) };
/// For reading pictures from a disk that wakes up.
const LIMIT: Duration = Duration::from_secs(4);
/// After no answer within `LIMIT`: a hard disk may need longer than that to turn.
const TRY_AGAIN: Duration = Duration::from_secs(1);
/// After the window was found: past the logo, and once more to be sure.
const SAMPLES_AT: [Duration; 2] = [Duration::from_secs(1), Duration::from_millis(3500)];

/// Where a session is.
enum Stage {
    Front(SessionRow),
    Behind,
    Gone,
}

fn stage(app: &App, run: RunId) -> Stage {
    let view = launch::session(app);
    match view.front {
        Some(row) if row.session == run => Stage::Front(row),
        _ if view.background.iter().any(|row| row.session == run) => Stage::Behind,
        _ => Stage::Gone,
    }
}

async fn leaves_front(stage: &impl Fn() -> Stage) {
    while matches!(stage(), Stage::Front(_)) {
        sleep(LOOK_EVERY).await;
    }
}

/// Follows a session to its end. Asked twice for the same one, the second returns at once.
pub async fn attach(app: &App, run: RunId) {
    follow(app, run, || stage(app, run)).await;
}

/// The sessions that a server started again has found alive.
pub async fn attach_running(app: App) {
    let folder = app.paths.overlays();
    let clean = move || platform::files::remove_leftovers(&folder).map_err(Error::from);
    if let Err(error) = app.workers.run("bezels", LIMIT, clean).await {
        log::debug!("the bezels are not tidied: {}", error.words());
    }
    let view = launch::session(&app);
    let runs = view.front.into_iter().chain(view.background).map(|row| row.session);
    let mut follows = tokio::task::JoinSet::new();
    for run in runs {
        let app = app.clone();
        follows.spawn(async move { attach(&app, run).await });
    }
    while follows.join_next().await.is_some() {}
}

/// What is drawn at this moment, for a page that has just connected.
// ponytail: on a desktop, a page that connects while another window is active draws until the game has it again.
pub fn shown(app: &App) -> Option<Event> {
    lock(&app.bezels.shown).as_ref().map(|(_, data)| news("bezel:show", data.clone()))
}

// ponytail: names in text until `events.rs` has them: only its owner may add a variant.
fn news(name: &str, data: Value) -> Event {
    Event::Addon { name: name.to_owned(), data }
}

/// Undoes what a follow leaves behind, however it ends: the server may drop it at any `await`.
struct Followed<'a> {
    app: &'a App,
    run: RunId,
}

impl Drop for Followed<'_> {
    fn drop(&mut self) {
        self.hide();
        lock(&self.app.bezels.followed).remove(&self.run);
    }
}

impl Followed<'_> {
    fn show(&self, placed: &Placed, space: Rect) {
        let mut shown = lock(&self.app.bezels.shown);
        let data = json!({"system_id": placed.system_id, "rect": placed.hole, "asset": placed.asset,
            "source": placed.source, "space": {"w": space.w, "h": space.h}});
        self.app.events.send(&news("bezel:show", data.clone()));
        *shown = Some((self.run, data));
    }

    /// Only one's own: the next game may already have its bezel.
    fn hide(&self) {
        let mut shown = lock(&self.app.bezels.shown);
        if shown.take_if(|(run, _)| *run == self.run).is_some() {
            self.app.events.send(&news("bezel:stop", json!({})));
        }
    }
}

/// Stops the thread that watches, however the wait for it ends.
struct Watching(Cancel);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn follow(app: &App, run: RunId, stage: impl Fn() -> Stage) {
    let Some(window) = &app.machine.bezel_window else { return };
    if !lock(&app.bezels.followed).insert(run) {
        return;
    }
    let followed = Followed { app, run };
    sleep(FIRST_LOOK).await;
    let mut is_late = false;
    loop {
        match stage() {
            Stage::Gone => return,
            Stage::Behind => {}
            Stage::Front(row) => match plan(app, &row).await {
                Err(error) => {
                    if !std::mem::replace(&mut is_late, true) {
                        log::warn!("no bezel yet for {}: {}", row.game.system_id, error.words());
                    }
                    sleep(TRY_AGAIN).await;
                }
                Ok(None) => leaves_front(&stage).await,
                Ok(Some(plan)) => {
                    let end = followed.watch(window, &plan, &stage).await;
                    followed.hide();
                    if let Err(error) = &end {
                        log::warn!("the window of {} cannot be followed: {error}", row.game.system_id);
                    }
                    // A window that closes may be a start screen, and the game's own comes after it.
                    // Otherwise nothing more is to be found until the game leaves and comes back.
                    if !matches!(end, Ok(BezelEnd::WindowGone)) {
                        leaves_front(&stage).await;
                    }
                }
            },
        }
        sleep(LOOK_EVERY).await;
    }
}

/// What is drawn around a game, and which window it goes with.
struct Plan {
    placed: Placed,
    shelf: Arc<Shelf>,
    watch: BezelWatch,
    space: Rect,
}

/// `None`: this session has no bezel. An error: nobody knows yet.
async fn plan(app: &App, row: &SessionRow) -> Result<Option<Plan>> {
    let system = row.game.system_id.clone();
    // The window of an emulator's own settings is a session of its system too, and no game.
    if row.kind == SessionKind::App || row.game.game_key == format!("{system}:settings") {
        return Ok(None);
    }
    let (of_worker, rom) = (app.clone(), text::base_name(&row.game.game_key).to_owned());
    let look = move || Ok::<_, Error>(plan_now(&of_worker, &system, &rom));
    app.workers.run("bezels", LIMIT, look).await
}

/// Blocks.
fn plan_now(app: &App, system: &SystemId, rom: &str) -> Option<Plan> {
    let declared = Declared::read(app, system);
    let shelf = Arc::new(Shelf::open_anyway(app, system));
    let placed = place(app, &shelf, system, Some(rom), &declared);
    if matches!(placed.source, Level::Off | Level::None) {
        return None;
    }
    let of_pack = || {
        let pack = packs::pack(app, &PackId::parse(system.as_str())?)?;
        pack.overlay.as_ref()?.wm_class.get("linux").cloned()
    };
    let classes = Some(declared.classes.clone()).filter(|classes| !classes.is_empty()).or_else(of_pack);
    let Some(classes) = classes else {
        log::info!("{system} has a bezel, and nobody says what its window is called");
        return None;
    };
    let watch = BezelWatch {
        classes,
        window: declared.place(),
        is_console: app.config.is_console,
        timeout: declared.timeout,
        samples_at: if placed.measure { SAMPLES_AT.to_vec() } else { Vec::new() },
    };
    Some(Plan { placed, shelf, watch, space: declared.window })
}

enum News {
    Ready,
    Focus(bool),
    /// The lit part of a sample.
    Seen(Option<Hole>),
    End(platform::Result<BezelEnd>),
}

/// The watch blocks for as long as the game lasts: a thread of its own, not one of the workers'.
fn begin(
    window: &Arc<dyn BezelWindow>,
    watch: BezelWatch,
) -> Result<(Watching, mpsc::UnboundedReceiver<News>)> {
    let (sender, news) = mpsc::unbounded_channel();
    let watching = Watching(Cancel::default());
    let (window, cancel) = (window.clone(), watching.0.clone());
    std::thread::Builder::new().name("bezel".to_owned()).spawn(move || {
        // Nobody listens any more: the cancel is on its way.
        let end = window.watch(&watch, &cancel, &mut |event| {
            let _ = sender.send(match event {
                BezelEvent::Ready => News::Ready,
                BezelEvent::Focus(is_active) => News::Focus(is_active),
                BezelEvent::Sample(picture) => News::Seen(lit_part(&picture)),
            });
        });
        let _ = sender.send(News::End(end));
    })?;
    Ok((watching, news))
}

impl Followed<'_> {
    async fn watch(
        &self,
        window: &Arc<dyn BezelWindow>,
        plan: &Plan,
        stage: &impl Fn() -> Stage,
    ) -> anyhow::Result<BezelEnd> {
        let (_watching, mut news) =
            begin(window, plan.watch.clone()).map_err(|error| anyhow::anyhow!(error.words()))?;
        let mut samples = Vec::new();
        let mut left = std::pin::pin!(leaves_front(stage));
        // Asked before every `show`: `left` looks from time to time only.
        let is_in_front = || matches!(stage(), Stage::Front(_));
        loop {
            let said = tokio::select! {
                said = news.recv() => said,
                () = &mut left => return Ok(BezelEnd::Cancelled),
            };
            match said {
                None => return Ok(BezelEnd::Cancelled),
                Some(News::End(end)) => return Ok(end?),
                Some(_) if !is_in_front() => return Ok(BezelEnd::Cancelled),
                Some(News::Ready) => self.show(&plan.placed, plan.space),
                Some(News::Focus(is_active)) => {
                    self.app.events.send(&news_of_focus(is_active));
                }
                Some(News::Seen(seen)) => {
                    samples.push(seen);
                    let [first, second] = samples[..] else { continue };
                    // Written on a disk that may take its time.
                    let hole = tokio::select! {
                        hole = self.learn(plan, first, second) => hole,
                        () = &mut left => return Ok(BezelEnd::Cancelled),
                    };
                    match hole {
                        Some(_) if !is_in_front() => return Ok(BezelEnd::Cancelled),
                        Some(_) => self.show(&Placed { hole, ..plan.placed.clone() }, plan.space),
                        None => {}
                    }
                }
            }
        }
    }

    /// `None`: the hole was right, or the pictures say nothing.
    async fn learn(&self, plan: &Plan, first: Option<Hole>, second: Option<Hole>) -> Option<Rect> {
        let window = super::hole::Size { w: plan.space.w, h: plan.space.h };
        let seen = agreed(first, second, window).filter(|seen| drawn::is_plausible(seen, window))?;
        let announced = plan.placed.announced?;
        let (app, shelf) = (self.app.clone(), plan.shelf.clone());
        let (system, console) = (plan.placed.system_id.clone(), plan.placed.console.clone());
        let learn = move || drawn::learn(&app, &shelf, system.as_str(), console.as_deref(), &announced, seen);
        let is_new = self.app.workers.run("bezels", LIMIT, learn).await;
        is_new
            .inspect_err(|error| log::warn!("the place of a game is not remembered: {}", error.words()))
            .ok()?
            .then_some(seen)
    }
}

fn news_of_focus(is_active: bool) -> Event {
    news("bezel:focus", json!({"active": is_active}))
}

#[cfg(test)]
mod tests;
