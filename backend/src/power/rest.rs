//! Rest mode, and every other way out of the console: closed games first. Spec 08 §1.4, §1.16.

use std::time::{Duration, Instant};

use axum::http::StatusCode;
use platform::{Os, SleepModel};

use super::{lock, sleep, standby};
use crate::{
    App, discord,
    foundation::{
        RunId,
        errors::{Error, Result},
    },
    launch::{self, Why},
};

/// Input that moves within this time would wake the PC again.
const QUIET: Duration = Duration::from_secs(2);
/// A hand left on a touchpad does not keep the PC up.
const LONGEST_QUIET_WAIT: Duration =
    if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(15) };
const LOOK_EVERY: Duration = Duration::from_millis(100);
const INPUT_LIMIT: Duration = Duration::from_secs(2);
/// The call may end after the wake, and the clock of Windows runs through the sleep.
const LONGEST_SLEEP: Duration = Duration::from_secs(365 * 24 * 3600);
/// Awake for so long after the PC accepted, nobody will say any more that it slept, or that it went off.
const REOPEN_AFTER: Duration = if cfg!(test) { Duration::from_secs(2) } else { Duration::from_secs(60) };
/// The program of the system has its own limit inside this one.
const OFF_LIMIT: Duration = Duration::from_secs(70);
/// What Discord gets to save its sign-in, as in the present editions.
const DISCORD_PATIENCE: Duration = Duration::from_secs(3);
const LEAVING: &str = "GameCore is closing.";
const GOING_OFF: &str = "The box is turning off.";

/// Closes every game, then the PC sleeps. Gives how many games would not end; ends after the wake where the
/// system says so. To its end, even when who asked has gone.
pub async fn rest(app: &App) -> Result<usize> {
    let refusal = match app.machine.capabilities.system {
        Os::Linux => "Couldn’t sleep. Update GameCore, then try again.",
        Os::Windows => "This PC can’t sleep right now. Turn it off instead.",
    };
    // Asked before a game is lost for nothing.
    let model = sleep::model(app).await;
    let Some(number) = lock(&app.power.rest).begin() else {
        return Err(Error::conflict("The box is already going to sleep."));
    };
    let app = app.clone();
    let done = tokio::spawn(async move {
        let mut guard = CallOff { app: app.clone(), is_armed: true };
        if model == SleepModel::None {
            log::warn!("rest: this PC offers no sleep");
            return Err(Error::refused(StatusCode::SERVICE_UNAVAILABLE, refusal));
        }
        launch::close_gate(&app, sleep::GATE);
        let survivors = close_games(&app, Why::PowerOff).await;
        if let Err(error) = fall_asleep(&app, model).await {
            log::warn!("rest: {}", error.words());
            return Err(Error::refused(StatusCode::SERVICE_UNAVAILABLE, refusal));
        }
        guard.is_armed = false;
        // Not in Modern Standby: the clock runs in its sleep, and its wake cannot be missed.
        if model == SleepModel::Suspend {
            tokio::spawn(reopen_later(app.clone(), number));
        }
        Ok(survivors.len())
    });
    done.await?
}

/// Takes the rest back unless the PC accepted it, also after a fault.
struct CallOff {
    app: App,
    is_armed: bool,
}

impl Drop for CallOff {
    fn drop(&mut self) {
        if self.is_armed {
            lock(&self.app.power.rest).call_off();
            launch::open_gate(&self.app);
        }
    }
}

async fn fall_asleep(app: &App, model: SleepModel) -> Result<()> {
    if !app.machine.sleep.announces_suspend() {
        let _alone = app.power.sleeps.lock().await;
        // The system may have announced one of its own meanwhile.
        if !lock(&app.power.rest).is_sleeping {
            sleep::go_to_sleep(app).await;
        }
    }
    wait_for_quiet(app).await;
    if model == SleepModel::ModernStandby {
        lock(&app.power.rest).darken(Instant::now());
    }
    suspend(app).await
}

async fn suspend(app: &App) -> Result<()> {
    let sleep = app.machine.sleep.clone();
    let asked = app.workers.run("the sleep", LONGEST_SLEEP, move || sleep.suspend()).await;
    lock(&app.power.rest).darkened(Instant::now());
    asked
}

/// The screen came back while something was still moving. The caller holds `sleeps`.
pub async fn sleep_again(app: &App) {
    log::info!("rest: the screen came back at once, it goes off again");
    lock(&app.power.rest).darken(Instant::now());
    wait_for_quiet(app).await;
    if let Err(error) = suspend(app).await {
        log::warn!("rest: the screen stays on: {}", error.words());
    }
}

/// The finger that chose the rest is still on its button. Nothing to wait for where no input ends a sleep that
/// begins.
async fn wait_for_quiet(app: &App) {
    let end = Instant::now() + LONGEST_QUIET_WAIT;
    loop {
        let sleep = app.machine.sleep.clone();
        let asked = move || Ok::<_, platform::Error>(sleep.input_idle());
        let of_system = match app.workers.run("the input", INPUT_LIMIT, asked).await {
            Ok(None) => return,
            Ok(Some(idle)) => idle,
            Err(_) => QUIET,
        };
        // The system does not see the pads.
        let of_pads = lock(&app.power.stages).since_press(Instant::now()).unwrap_or(QUIET);
        let missing = QUIET.saturating_sub(of_system.min(of_pads));
        if missing.is_zero() {
            return;
        }
        if Instant::now() >= end {
            return log::warn!(
                "rest: something still moves after {LONGEST_QUIET_WAIT:?}, the PC sleeps anyway"
            );
        }
        tokio::time::sleep(missing.clamp(LOOK_EVERY, LONGEST_QUIET_WAIT)).await;
    }
}

/// The PC accepted to sleep, and nobody said that it woke: it is awake, since this runs.
async fn reopen_later(app: App, number: u64) {
    tokio::time::sleep(REOPEN_AFTER).await;
    let _alone = app.power.sleeps.lock().await;
    let is_forgotten = {
        let rest = lock(&app.power.rest);
        rest.is_resting && rest.rest_number == number
    };
    if is_forgotten {
        log::warn!("rest: no wake was said {REOPEN_AFTER:?} after the PC accepted to sleep");
        sleep::wake_up(&app).await;
    }
}

/// Every game and Discord, side by side: one that does not end must not cost the time of the others. Gives the
/// games that would not end.
pub async fn close_games(app: &App, why: Why) -> Vec<RunId> {
    let patience = match why {
        Why::Sleep => DISCORD_PATIENCE.min(app.machine.sleep.sweep_budget().exit),
        _ => DISCORD_PATIENCE,
    };
    let (survivors, ()) = tokio::join!(launch::end_all(app, why), discord::close(app, patience));
    if !survivors.is_empty() {
        log::error!("still running: {survivors:?}");
    }
    survivors
}

/// Closes every game without a sleep. `is_leaving`: the caller stops GameCore next, so no game may start any
/// more; if GameCore is still there after a minute, launches are allowed again.
pub async fn close(app: &App, is_leaving: bool) -> Result<Vec<RunId>> {
    let app = app.clone();
    let closed = tokio::spawn(async move {
        launch::close_gate(&app, LEAVING);
        let survivors = close_games(&app, Why::Leaving).await;
        if is_leaving {
            tokio::spawn(open_gate_later(app));
        } else {
            open_gate(&app);
        }
        survivors
    });
    Ok(closed.await?)
}

/// The desktop is shown. Where it is another session, the programs of this one end with it: their saves come
/// first. Elsewhere the suspended windows leave it free.
pub async fn go_to_desktop(app: &App) -> Result<()> {
    if app.machine.power.is_desktop_apart() && app.config.is_console {
        close(app, true).await?;
    } else {
        launch::clear_screen(app).await;
    }
    standby::set_desktop(app, true).await;
    Ok(())
}

pub async fn come_back(app: &App) {
    open_gate(app);
    standby::set_desktop(app, false).await;
}

pub async fn turn_off(app: &App, is_restart: bool) -> Result<()> {
    let app = app.clone();
    let done = tokio::spawn(async move {
        launch::close_gate(&app, GOING_OFF);
        close_games(&app, Why::PowerOff).await;
        let (power, force) = (app.machine.power.clone(), app.config.is_console);
        let ask = move || if is_restart { power.restart(force) } else { power.shut_down(force) };
        let asked = app.workers.run("the power", OFF_LIMIT, ask).await;
        if let Err(error) = asked {
            open_gate(&app);
            log::error!("the PC refuses to go off: {}", error.words());
            let what = if is_restart { "restart" } else { "turn off" };
            return Err(Error::unavailable(format!("This PC can’t {what} right now. Try again.")));
        }
        tokio::spawn(open_gate_later(app));
        Ok(())
    });
    done.await?
}

async fn open_gate_later(app: App) {
    tokio::time::sleep(REOPEN_AFTER).await;
    log::warn!("GameCore is still here {REOPEN_AFTER:?} after it was left");
    open_gate(&app);
}

/// A rest that has begun meanwhile keeps it closed.
fn open_gate(app: &App) {
    if !lock(&app.power.rest).is_busy() {
        launch::open_gate(app);
    }
}
