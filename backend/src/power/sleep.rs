//! Every sleep and every wake of the PC, whoever asked. Spec 08 §1.5 to §1.7.
//!
//! A sleep closes the games inside the time the system gives, switches the pads off and covers the interface.
//! A wake gives the player a TV that shows a picture before the interface says so.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use platform::{Os, SleepModel, SystemEvent};
use tokio::{sync::mpsc, task::JoinSet};

use super::{
    lock, rest,
    rest_state::{Meaning, Word},
    standby, wake_rights,
};
use crate::{
    App, controllers, discord,
    foundation::{errors::Result, events::Event},
    launch::{self, Why},
    settings::display,
};

pub const GATE: &str = "The box is going to sleep.";
const LINK_LIMIT: Duration = Duration::from_secs(10);
/// Each time the PC is asked how it sleeps, or to listen.
const ASK_LIMIT: Duration = Duration::from_secs(5);
/// Windows searches its journal.
const WAKE_LOG_LIMIT: Duration = Duration::from_secs(15);
const WINDOW_LIMIT: Duration = Duration::from_secs(5);

/// Listens for as long as the server lives.
pub async fn follow(app: App) {
    let sleep = app.machine.sleep.clone();
    let events = match app.workers.run("sleep", ASK_LIMIT, move || sleep.events()).await {
        Ok(events) => events,
        Err(error) => return log::warn!("a sleep or a wake will not be noticed: {}", error.words()),
    };
    remember_wakes(&app).await;
    // A thread of its own: a blocking one of the runtime would never be free again.
    let (sender, mut received) = mpsc::channel(1);
    let bridge = move || {
        while let Ok(event) = events.recv() {
            if sender.blocking_send(event).is_err() {
                return;
            }
        }
    };
    if let Err(error) = std::thread::Builder::new().name("sleep events".to_owned()).spawn(bridge) {
        return log::warn!("a sleep or a wake will not be noticed: {error}");
    }
    while let Some(event) = received.recv().await {
        match event {
            SystemEvent::GoingToSleep(hold) => {
                act_on(&app, Word::GoingToSleep).await;
                // The PC may sleep from here.
                drop(hold);
            }
            SystemEvent::Woke => act_on(&app, Word::Woke).await,
            SystemEvent::ScreenOff => act_on(&app, Word::ScreenOff).await,
            SystemEvent::ScreenOn => act_on(&app, Word::ScreenOn).await,
        }
    }
}

/// A pad was pressed while the PC rests, and not by the press that chose it.
pub async fn on_press(app: &App) {
    // A sleep or a wake is under way, or the answer to the press before: a stick sends hundreds of them.
    let Ok(_alone) = app.power.sleeps.try_lock() else { return };
    let now = Instant::now();
    let meaning = lock(&app.power.rest).meaning(Word::Press, SleepModel::ModernStandby, now);
    if meaning == Meaning::Wake {
        wake_up(app).await;
    } else {
        app.power.complaints.hear("the screen", &standby::light(app).await);
    }
}

async fn act_on(app: &App, word: Word) {
    let model = match word {
        Word::ScreenOff | Word::ScreenOn => model(app).await,
        // They mean the same everywhere, and the system waits.
        _ => SleepModel::Suspend,
    };
    let _alone = app.power.sleeps.lock().await;
    let meaning = lock(&app.power.rest).meaning(word, model, Instant::now());
    match meaning {
        Meaning::Nothing => {}
        Meaning::Sleep => go_to_sleep(app).await,
        Meaning::Wake => wake_up(app).await,
        Meaning::SleepAgain => rest::sleep_again(app).await,
    }
}

pub async fn model(app: &App) -> SleepModel {
    let sleep = app.machine.sleep.clone();
    let model = app.workers.run("sleep", ASK_LIMIT, move || Ok::<_, platform::Error>(sleep.model())).await;
    model.unwrap_or(SleepModel::None)
}

/// Everything that must be done before the PC sleeps, inside the time the system gives. The caller holds
/// `sleeps`.
pub async fn go_to_sleep(app: &App) {
    log::info!("the PC goes to sleep");
    lock(&app.power.rest).announce(Instant::now());
    app.events.send(&Event::PowerSleeping {});
    launch::close_gate(app, GATE);
    lock(&app.power.rest).was_swept = true;
    let budget = app.machine.sleep.sweep_budget().whole;
    // The counters of Linux move while it is awake too. The journal of Windows has only wakes, so the mark of
    // the last one holds, and reading it could take the whole budget.
    let is_mark_old = app.machine.capabilities.system == Os::Linux;
    let mark = async {
        if is_mark_old {
            step("the mark of this sleep", mark_wakes(app.clone(), budget)).await;
        }
    };
    let steps = async {
        tokio::join!(
            step("closing the games", close_everything(app.clone(), Why::Sleep)),
            step("switching the pads off", switch_pads_off(app.clone(), budget)),
            mark,
        )
    };
    if tokio::time::timeout(budget, steps).await.is_err() {
        log::warn!(
            "not everything is closed after {budget:?}: the PC sleeps, the rest follows after the wake"
        );
    }
}

/// The games and Discord, side by side: one that does not end must not cost the time of the others.
async fn close_everything(app: App, why: Why) {
    let (survivors, ()) = tokio::join!(launch::end_all(&app, why), discord::hide(&app));
    if !survivors.is_empty() {
        log::error!("still running as the PC goes to sleep: {survivors:?}");
    }
}

/// A pad left on calls the PC back as its link ends, and wakes it.
async fn switch_pads_off(app: App, limit: Duration) {
    let (sleep, pads) = (app.machine.sleep.clone(), wake_rights::pads(&app));
    match app.workers.run("the pads", limit, move || sleep.disconnect_pads(&pads)).await {
        Ok(0) => {}
        Ok(count) => log::info!("{count} pads switched off for the sleep"),
        Err(error) => log::warn!("the pads stay on: {}", error.words()),
    }
}

/// What the player is owed after a sleep, in this order; one step that fails does not cost the others. The
/// caller holds `sleeps`.
pub async fn wake_up(app: &App) {
    log::info!("the PC is awake");
    app.power.wakes.fetch_add(1, Ordering::SeqCst);
    // First: what comes after may itself move a counter.
    let since = lock(&app.power.wake_mark).clone();
    let sleep = app.machine.sleep.clone();
    let of_reason = app.clone();
    let reason = tokio::spawn(async move {
        let ask = move || Ok::<_, platform::Error>(sleep.wake_reason(&since));
        match of_reason.workers.run("the wake log", WAKE_LOG_LIMIT, ask).await {
            Ok(Some(reason)) => log::info!("woken by {reason}"),
            Ok(None) => log::info!("the PC does not say what woke it"),
            Err(error) => log::info!("what woke the PC is not known: {}", error.words()),
        }
    });
    if std::mem::take(&mut lock(&app.power.rest).was_swept) {
        step("closing what outlived the sleep", close_everything(app.clone(), Why::Sleep)).await;
    }
    lock(&app.power.rest).end_rest();
    launch::open_gate(app);
    standby::exit(app).await;
    step("waiting for the TV", wait_for_picture(app.clone())).await;
    // What a client reads after it connects again: never counted before the TV shows something.
    let resumes = lock(&app.power.rest).show();
    app.events.send(&Event::PowerResumed { resumes });
    step("the interface in front", raise_interface(app.clone())).await;
    controllers::request_reprofile(app);
    wake_rights::ask_again(app);
    let of_mark = app.clone();
    tokio::spawn(async move {
        let _ = reason.await;
        remember_wakes(&of_mark).await;
    });
}

/// The link of the TV is up a moment before its picture.
async fn wait_for_picture(app: App) {
    let limit = LINK_LIMIT + Duration::from_secs(2);
    let lit = standby::on_screen(&app, limit, |screen| Ok(screen.wait_until_lit(LINK_LIMIT))).await;
    if !matches!(lit, Ok(true)) {
        log::warn!("the TV does not answer: the wake goes on");
    }
    let of_mode = app.clone();
    step("the confirmed display mode", async move { display::restore_confirmed(&of_mode).await }).await;
    let settle = standby::settings(&app).await.map_or(0.0, |settings| settings.wake_settle_secs);
    tokio::time::sleep(Duration::from_secs_f64(settle)).await;
}

/// On a console only: the owner of a PC finds the window that was there.
async fn raise_interface(app: App) {
    if !app.config.is_console {
        return;
    }
    let windows = app.machine.game_windows.clone();
    let raised: Result<bool> =
        app.workers.run("windows", WINDOW_LIMIT, move || windows.raise_interface()).await;
    if let Err(error) = raised {
        log::info!("the interface is not brought to the front: {}", error.words());
    }
}

/// Where the list of the wakes stands now: what comes after it is the next one.
async fn remember_wakes(app: &App) {
    mark_wakes(app.clone(), WAKE_LOG_LIMIT).await;
}

async fn mark_wakes(app: App, limit: Duration) {
    let sleep = app.machine.sleep.clone();
    let mark =
        app.workers.run("the wake log", limit, move || Ok::<_, platform::Error>(sleep.wake_mark())).await;
    if let Ok(mark) = mark {
        *lock(&app.power.wake_mark) = mark;
    }
}

/// Does one step apart: a fault in it costs that step only. Dropping this ends it.
async fn step(what: &str, work: impl Future<Output = ()> + Send + 'static) {
    let mut alone = JoinSet::new();
    alone.spawn(work);
    if let Some(Err(fault)) = alone.join_next().await {
        log::error!("{what}: {fault}");
    }
}
