//! Does what `stages` decides: the screen, the idle timers, the words for the interface. Spec 08 §1.1.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use platform::Screen as PcScreen;

use super::{
    idle_timers, lock, saving,
    settings::{Change, Settings},
    sleep,
    stages::{Press, Screen, Stage},
};
use crate::{
    App, discord,
    foundation::{errors::Result, events::Event},
    launch,
};

const TICK: Duration = Duration::from_secs(15);
/// Two programs that may each take 5 s.
const SCREEN_LIMIT: Duration = Duration::from_secs(12);
/// Several programs, one after the other.
const TIMERS_LIMIT: Duration = Duration::from_secs(30);
const SETTINGS_LIMIT: Duration = Duration::from_secs(5);
/// How long the interface gets to fade to black.
const FADE: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(3) };

pub async fn watch(app: App) {
    loop {
        tokio::time::sleep(TICK).await;
        tick(&app).await;
    }
}

pub(super) async fn tick(app: &App) {
    let settings = match settings(app).await {
        Ok(settings) => settings,
        Err(error) => return log::warn!("standby: {}", error.words()),
    };
    let screen = if lock(&app.power.rest).is_busy() {
        Screen::Resting
    } else if launch::session(app).front.is_some() || discord::state(app).get("open") == Some(&true.into()) {
        Screen::Playing
    } else {
        Screen::Interface
    };
    let tick = lock(&app.power.stages).tick(Instant::now(), &settings, screen);
    if tick.settles_timers {
        app.power.complaints.hear("the idle timers of the PC", &settle_timers(app).await);
    }
    if tick.tells_system {
        tell_system(app).await;
    }
    match tick.enters {
        Some(Stage::Screensaver) => {
            if announce(app, Stage::Screensaver, &Event::StandbyScreensaver {}) {
                log::info!("standby: screensaver");
            }
        }
        Some(Stage::Sleep) => go_dark(app).await,
        Some(Stage::Active) | None => {}
    }
}

pub fn on_input(app: &App) {
    let now = Instant::now();
    let (is_resting, is_guard_over) = {
        let rest = lock(&app.power.rest);
        (rest.is_busy(), rest.is_guard_over(now))
    };
    let press = lock(&app.power.stages).press(now, is_resting);
    if is_resting && is_guard_over {
        let app = app.clone();
        tokio::spawn(async move { sleep::on_press(&app).await });
    } else if press != Press::default() {
        tokio::spawn(answer_press(app.clone(), press));
    }
}

/// Tells the interface which stage begins, unless a press has ended it while the tick was asking the PC. Under
/// the lock: the `standby:exit` of a press then always comes after.
fn announce(app: &App, stage: Stage, event: &Event) -> bool {
    let stages = lock(&app.power.stages);
    let is_still_so = stages.stage == stage;
    if is_still_so {
        app.events.send(event);
    }
    is_still_so
}

async fn answer_press(app: App, press: Press) {
    let tell = async {
        if press.tells_system {
            tell_system(&app).await;
        }
    };
    let light_up = async {
        if press.wakes {
            exit(&app).await;
        } else if press.lights {
            let lit = light(&app).await;
            app.power.complaints.hear("the screen", &lit);
        }
    };
    // Side by side: a session bus that hangs must not keep the TV dark.
    tokio::join!(tell, light_up);
}

/// The system's own timers begin again.
async fn tell_system(app: &App) {
    let told = on_screen(app, SCREEN_LIMIT, |screen| Ok(screen.signal_activity()?)).await;
    app.power.complaints.hear("the PC is not told that somebody plays", &told);
}

/// The screen goes off once the interface is black, so that nobody sees it cut.
async fn go_dark(app: &App) {
    let is_black = Arc::new(tokio::sync::Notify::new());
    *lock(&app.power.dark) = is_black.clone();
    if !announce(app, Stage::Sleep, &Event::StandbySleep {}) {
        return;
    }
    log::info!("standby: the screen goes dark");
    if app.events.has_clients() && tokio::time::timeout(FADE, is_black.notified()).await.is_err() {
        log::info!("standby: no interface says it is black, the screen goes off all the same");
    }
    let _alone = app.power.screen.lock().await;
    // A press during the fade.
    if lock(&app.power.stages).stage != Stage::Sleep {
        return;
    }
    let dark = on_screen(app, SCREEN_LIMIT, |screen| Ok(screen.turn(false)?)).await;
    app.power.complaints.hear("the screen", &dark);
    if app.config.is_console {
        let note = app.power.plan_note.clone();
        let saved = on_screen(app, SCREEN_LIMIT, move |screen| saving::save(screen, &lock(&note))).await;
        app.power.complaints.hear("power saving", &saved);
    }
}

/// The interface is black.
pub fn interface_is_dark(app: &App) {
    // Kept for a wait that begins just after.
    lock(&app.power.dark).notify_one();
}

/// Wakes the console whatever it believes: the TV may be dark while the stage says active. To its end, even
/// when who asked has gone.
pub async fn exit(app: &App) {
    let app = app.clone();
    let done = tokio::spawn(async move {
        {
            let mut stages = lock(&app.power.stages);
            if stages.stage != Stage::Active {
                log::info!("standby: awake");
            }
            stages.wake(Instant::now());
        }
        let lit = light(&app).await;
        app.power.complaints.hear("the screen", &lit);
        app.events.send(&Event::StandbyExit {});
    });
    if let Err(fault) = done.await {
        log::error!("standby: the wake: {fault}");
    }
}

/// The screen is on, and the PC runs at its full speed.
pub async fn light(app: &App) -> Result<()> {
    let _alone = app.power.screen.lock().await;
    let lit = on_screen(app, SCREEN_LIMIT, |screen| Ok(screen.turn(true)?)).await;
    let (note, is_console) = (app.power.plan_note.clone(), app.config.is_console);
    let restore = move |screen: &dyn PcScreen| saving::restore(screen, &lock(&note), is_console);
    let restored = on_screen(app, SCREEN_LIMIT, restore).await;
    app.power.complaints.hear("power saving", &restored);
    lit
}

/// Takes the idle timers, or gives them back: from the settings and the place as they are at this moment, so
/// that two callers at once end on the last word.
pub async fn settle_timers(app: &App) -> Result<()> {
    let of_worker = app.clone();
    on_screen(app, TIMERS_LIMIT, move |screen| {
        let app = of_worker;
        let note = lock(&app.power.timers_note);
        let is_console = app.config.is_console;
        let is_ours = is_console && !app.stopping.is_cancelled() && !lock(&app.power.stages).is_on_desktop;
        // An X server knows nothing of a game, whatever the player wants of standby.
        let held = if is_ours { screen.hold_x_timers() } else { Ok(()) };
        if is_ours && read(&app).enabled {
            idle_timers::claim(screen, &note)?;
        } else {
            idle_timers::release(screen, &note)?;
        }
        Ok(held?)
    })
    .await
}

/// The player goes to the desktop of the PC, or comes back from it.
pub async fn set_desktop(app: &App, is_there: bool) {
    log::info!("{} the desktop", if is_there { "on" } else { "back from" });
    {
        let mut stages = lock(&app.power.stages);
        stages.is_on_desktop = is_there;
        stages.touch(Instant::now());
    }
    app.power.complaints.hear("the idle timers of the PC", &settle_timers(app).await);
}

pub fn stage(app: &App) -> Stage {
    lock(&app.power.stages).stage
}

pub async fn settings(app: &App) -> Result<Settings> {
    let of_worker = app.clone();
    app.workers
        .run("files", SETTINGS_LIMIT, move || Ok::<_, crate::foundation::Error>(read(&of_worker)))
        .await
}

pub async fn change_settings(app: &App, asked: Change) -> Result<Settings> {
    let of_worker = app.clone();
    let change = move || {
        of_worker.power.settings.change(|file| {
            let changed = Settings::read(file, of_worker.config.is_console).with(&asked);
            changed.write(file);
            Ok(changed)
        })
    };
    let saved = app.workers.run("files", SETTINGS_LIMIT, change).await?;
    if let Some(enabled) = asked.enabled {
        app.power.complaints.hear("the idle timers of the PC", &settle_timers(app).await);
        // Switched off from a phone, it is because the TV is dark.
        if !enabled {
            exit(app).await;
        }
    }
    Ok(saved)
}

fn read(app: &App) -> Settings {
    Settings::read(&app.power.settings.read(), app.config.is_console)
}

pub(super) async fn on_screen<T: Send + 'static>(
    app: &App,
    limit: Duration,
    work: impl FnOnce(&dyn PcScreen) -> Result<T> + Send + 'static,
) -> Result<T> {
    let screen = app.machine.screen.clone();
    app.workers.run("the screen", limit, move || work(&*screen)).await
}
