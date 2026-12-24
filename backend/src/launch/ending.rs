//! The end of a game: the only place where one is ended, and where what it held is given back.
//! docs/architecture, "The launch and the saves".

mod kept_settings;

use std::{sync::Arc, time::Duration};

use platform::{CloseHint, Os, SweepBudget};
use tokio::time::Instant;

pub use self::kept_settings::KeptSettings;
use super::{
    SessionState, Why, session_file,
    sessions::{Ended, Session},
};
use crate::{
    App,
    foundation::{Error, Event, RunId, crash_point, errors::Result},
    packs::{Install, PackKind, PlanKind},
    power, profiles,
};

/// For a program that was asked to leave. RetroArch takes half a second and melonDS one and a half, on a fast
/// disk: cut short, the save is lost, and one that is ready sooner is not waited for.
const LEAVES: Duration = Duration::from_secs(6);
/// DuckStation holds a save for 5 s of the game's time: this is for a PC that runs it at a third of its speed.
const LATE_SAVE: Duration = Duration::from_secs(15);
/// After it was ended by force.
const FORCED: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// To give the saves back, which may copy them to another disk.
const SAVES: Duration = Duration::from_secs(15);
const LIMIT: Duration = Duration::from_secs(10);
/// Less is not a game that was played, and one that ends by itself this soon never ran.
const DIED_AT_START: Duration = Duration::from_secs(5);
/// Every wait of a normal close, and some more.
const SOMEBODY_ELSE: Duration = Duration::from_secs(45);
/// For a launch that has passed the gate to become a game.
const STARTING: Duration = Duration::from_secs(15);

/// Whether anything of the game is left. One that cannot be told is still there.
pub async fn is_alive(app: &App, session: &Arc<Session>) -> bool {
    let tree = session.tree.clone();
    app.workers.run("games", LIMIT, move || tree.is_alive()).await.unwrap_or(true)
}

async fn is_gone_within(app: &App, session: &Arc<Session>, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    loop {
        if session.over.is_cancelled() || !is_alive(app, session).await {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Ends one game. Its saves are given back when this returns.
///
/// Closed twice, a game is asked once: RetroArch asked again leaves without saving.
pub async fn end(app: &App, session: &Arc<Session>, why: Why) -> Result<()> {
    let sessions = &app.launch.sessions;
    let budget = (why == Why::Sleep).then(|| app.machine.sleep.sweep_budget());
    if !sessions.begin_close(session.run) {
        // A sleep does not wait for the save the first one waits for.
        if let Some(SweepBudget { exit, .. }) = budget
            && !is_gone_within(app, session, exit).await
        {
            force(app, session).await;
        }
        return match tokio::time::timeout(SOMEBODY_ELSE, session.over.cancelled()).await {
            Ok(()) => Ok(()),
            Err(_) => Err(does_not_end(session)),
        };
    }
    log::info!("{} is closed: {why:?}", session.plan.game.game_key);
    session.window_wait.cancel();
    let kept = ask_and_wait(app, session, budget).await;
    crash_point("ending:asked");
    if is_alive(app, session).await {
        force(app, session).await;
        let limit = budget.map_or(FORCED, |budget| budget.force);
        if !is_gone_within(app, session, limit).await {
            sessions.give_up_close(session.run);
            return Err(does_not_end(session));
        }
    }
    crash_point("ending:ended");
    finish(app, session, kept).await;
    Ok(())
}

fn does_not_end(session: &Session) -> Error {
    Error::unavailable(format!("{} does not close. Restart the PC from the Power menu.", session.plan.label))
}

async fn force(app: &App, session: &Arc<Session>) {
    let tree = session.tree.clone();
    if let Err(error) = app.workers.run("processes", LIMIT, move || tree.terminate()).await {
        log::warn!("{} was not ended: {}", session.plan.game.game_key, error.words());
    }
}

/// Gives the emulator the time to write what it still holds, where its pack says that it holds something.
async fn ask_and_wait(
    app: &App,
    session: &Arc<Session>,
    budget: Option<SweepBudget>,
) -> Option<KeptSettings> {
    // The pack speaks of its emulator, which a port runs without.
    let pack = session.plan.pack.as_ref().filter(|_| session.plan.kind != PlanKind::Port)?;
    let launch = pack.launch.as_ref()?;
    let is_late = launch.late_save.is_some() && budget.is_none();
    if !launch.saves_on_close && !is_late {
        return None;
    }
    thaw(app, session).await;
    let mut kept = None;
    let mut is_asked = false;
    if launch.saves_on_close {
        // A sandbox told to end kills what it holds, and Windows has no signal.
        let is_flatpak = matches!(pack.install, Some(Install::Flatpak { .. }));
        let by_window = is_flatpak || app.machine.capabilities.system == Os::Windows;
        let how = if by_window { CloseHint::CloseWindow } else { CloseHint::EndSignal };
        if by_window {
            kept = KeptSettings::of(app, session).await;
        }
        let tree = session.tree.clone();
        let asked = app.workers.run("processes", LIMIT, move || tree.ask_to_close(how)).await;
        is_asked = asked.unwrap_or_else(|error| {
            log::warn!("{} was not asked to leave: {}", session.plan.game.game_key, error.words());
            false
        });
    }
    if is_asked {
        is_gone_within(app, session, budget.map_or(LEAVES, |budget| budget.exit)).await;
    } else if is_late {
        super::window::raise_interface(app).await;
        let mut plan = session.plan.clone();
        plan.pack = Some(pack.clone());
        tokio::select! {
            // The game may end by itself meanwhile.
            _ = is_gone_within(app, session, LATE_SAVE) => {}
            is_written = profiles::wait_late_saves(app, &plan, LATE_SAVE) => {
                if !is_written {
                    log::warn!("{}: its last save may be missing", session.plan.game.game_key);
                }
            }
        }
    }
    kept
}

/// A frozen program cannot obey. Its state stays "suspended": these seconds are not played.
async fn thaw(app: &App, session: &Arc<Session>) {
    let _alone = app.launch.sessions.moves.lock().await;
    if app.launch.sessions.state(session.run) != Some(SessionState::Background) {
        return;
    }
    let tree = session.tree.clone();
    if let Err(error) = app.workers.run("processes", LIMIT, move || tree.resume()).await {
        log::warn!("{} stays frozen: {}", session.plan.game.game_key, error.words());
    }
}

/// Finishes the games that ended by themselves: a dead one holds no place.
pub async fn finish_the_dead(app: &App) {
    let sessions = &app.launch.sessions;
    for session in sessions.all() {
        // One being closed is finished by who closes it, with the settings it kept.
        if !sessions.is_closing(session.run) && !is_alive(app, &session).await {
            finish(app, &session, None).await;
        }
    }
}

/// Puts everything back once the processes are gone, in this order: settings, saves, place, play time. Done
/// once for each game, whoever asks; the others wait for it.
pub async fn finish(app: &App, session: &Arc<Session>, kept: Option<KeptSettings>) {
    let sessions = &app.launch.sessions;
    let Some(Ended { played, was_closed }) = sessions.begin_end(session.run) else {
        session.over.cancelled().await;
        return;
    };
    session.window_wait.cancel();
    if let Some(kept) = kept {
        kept.put_back(app).await;
    }
    release_saves(app, session.run).await;
    crash_point("ending:released");
    sessions.remove(session.run);
    session_file::save(app).await;
    crash_point("ending:forgotten");
    if played > DIED_AT_START {
        record(app, session, played).await;
    }
    session.over.cancel();

    let game = session.plan.game.clone();
    log::info!("{} has ended after {played:?}", game.game_key);
    let elapsed = played.as_secs();
    app.events.send(&Event::GameFinished { game: game.clone(), elapsed, session: session.run });
    if played <= DIED_AT_START && !was_closed && is_of_gamecore(session) {
        let label = &session.plan.label;
        app.events.send(&Event::GameFailed {
            game,
            detail: format!(
                "The {label} emulator closed as it started. Try again, or install it again in Settings > \
                 Emulators & apps."
            ),
        });
    }
    if sessions.front().is_none() {
        power::on_session(app);
    }
}

/// An error is logged only: the ledger of the placed saves is on the disk, and is read again at the next start.
pub async fn release_saves(app: &App, run: RunId) {
    match tokio::time::timeout(SAVES, profiles::release_saves(app, run)).await {
        Ok(released) => {
            if let Err(error) = released {
                log::error!("the saves were not given back: {}", error.words());
            }
        }
        Err(_) => log::error!("the saves were not given back in {SAVES:?}"),
    }
}

async fn record(app: &App, session: &Arc<Session>, played: Duration) {
    let (of_worker, game, player) = (app.clone(), session.plan.game.clone(), session.player.clone());
    let recorded = app.workers.run("playtime", LIMIT, move || {
        profiles::add_playtime(&of_worker, player.as_deref(), &game, played, jiff::ZonedDateTime::now())
    });
    if let Err(error) = recorded.await {
        log::error!("{}: its play time is lost: {}", session.plan.game.game_key, error.words());
    }
}

/// An emulator GameCore installed. Another program may well end as it hands over to the game.
fn is_of_gamecore(session: &Session) -> bool {
    let is_from_a_store = session.plan.args.iter().any(|word| word == "--app-id");
    session.plan.kind == PlanKind::Game
        && !is_from_a_store
        && session
            .plan
            .pack
            .as_ref()
            .is_some_and(|pack| pack.kind == PackKind::Emulator && pack.install.is_some())
}

/// Ends them all at once, and beside them a launch that has passed the gate as soon as it is a game. Gives
/// those that would not end.
pub async fn end_all(app: &App, why: Why) -> Vec<RunId> {
    let sessions = &app.launch.sessions;
    let limit =
        if why == Why::Sleep { STARTING.min(app.machine.sleep.sweep_budget().whole) } else { STARTING };
    let started = async {
        loop {
            let settled = sessions.settled.notified();
            if !sessions.is_claimed() {
                break;
            }
            settled.await;
        }
    };
    let mut ending = tokio::task::JoinSet::new();
    let mut asked = Vec::new();
    let mut end_those_left = || {
        for session in sessions.all() {
            if !asked.contains(&session.run) {
                asked.push(session.run);
                let app = app.clone();
                ending.spawn(async move { (session.run, end(&app, &session, why).await) });
            }
        }
    };
    // A launch may wait for its pads longer than the PC waits to sleep.
    end_those_left();
    if tokio::time::timeout(limit, started).await.is_err() {
        log::warn!("a launch is still starting after {limit:?}");
    }
    end_those_left();
    let mut survivors = Vec::new();
    for (run, ended) in ending.join_all().await {
        if let Err(error) = ended {
            log::warn!("{}", error.words());
            survivors.push(run);
        }
    }
    survivors.sort_unstable();
    survivors
}
