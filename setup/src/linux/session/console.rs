//! The session of a console: SDDM starts it in the player's account, and there is no desktop behind it.
//!
//! When it ends SDDM signs in again, which opens GameCore again: a player is never left with nothing.

use std::{env, fs, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail};
use platform::DisplayMode;
use serde::Deserialize;

use super::{
    installed,
    runtime::{LEAVE, Runtime, log, root_is_at_work},
    signals::Signals,
    user_units::{INTERFACE, TARGET, Units},
    window_manager::{Look, WindowManager},
};
use crate::{command::command, linux::pc::Pc};

const PAUSE: Duration = Duration::from_millis(500);
/// The interface is asked about every fourth pause.
const PAUSES: u32 = 4;
/// For a TV that wakes slower than the PC.
const FIRST_SCREEN: Duration = Duration::from_secs(5);
/// What the units of the player learn from this session.
const GIVEN: [&str; 4] = ["DISPLAY", "XAUTHORITY", "XDG_SESSION_ID", "XDG_SESSION_TYPE"];
const NAMES: [&str; 2] = ["XDG_SESSION_DESKTOP", "XDG_CURRENT_DESKTOP"];

pub fn run(pc: &Pc) -> Result<()> {
    let display = env::var("DISPLAY").context("this session is started by SDDM, on X11")?;
    let cookie = env::var("XAUTHORITY").ok();
    let signals = Signals::listen()?;
    let runtime = Runtime::open()?;
    // Of a session that was killed: it would send this one to the desktop.
    runtime.take(LEAVE);
    runtime.declare(&display, cookie.as_deref(), Some("gamecore"))?;
    let units = Units::of_this_account(pc)?;
    let outcome = live(&units, &runtime, &signals);
    if let Err(error) = &outcome {
        log(&format!("{error:#}"));
    }
    end(&units, &runtime);
    outcome
}

fn live(units: &Units, runtime: &Runtime, signals: &Signals) -> Result<()> {
    let known: Vec<_> = GIVEN.iter().copied().filter(|name| env::var_os(name).is_some()).collect();
    units.tell(&[&["import-environment"], known.as_slice()].concat())?;
    units.tell(&["set-environment", "XDG_SESSION_DESKTOP=gamecore", "XDG_CURRENT_DESKTOP=GameCore"])?;
    let mut windows = WindowManager::new(runtime.path("wm"))?;
    windows.look()?;
    let data = installed::find()?.data;
    let mut waits_for_screen = true;
    for _ in 0..FIRST_SCREEN.as_secs() {
        waits_for_screen = !put_mode(&data);
        if !waits_for_screen || signals.wait(Duration::from_secs(1)) {
            break;
        }
    }
    hide_pointer();
    // An application of before leaves them here, and a console starts them at the sign-in.
    if let Err(error) = units.belong_to_the_session(false) {
        log(&format!("the units of the addons stay where they are: {error:#}"));
    }
    // It gave up after five crashes in a minute: this is another session.
    let _ = units.tell(&["reset-failed", INTERFACE]);
    units.tell(&["start", TARGET])?;
    log("GameCore is open");
    let mut pauses = 0;
    let mut was_missing = false;
    loop {
        if signals.wait(PAUSE) {
            log("the session is told to end");
            return Ok(());
        }
        if windows.look()? == Look::Closed {
            log("the window manager was closed");
            return Ok(());
        }
        pauses += 1;
        if pauses % PAUSES != 0 {
            continue;
        }
        if waits_for_screen {
            waits_for_screen = !put_mode(&data);
        }
        // An update stops it too, and starts it again.
        let is_missing = !units.interface_is_open() && !root_is_at_work();
        if is_missing && was_missing {
            log("the interface has ended");
            return Ok(());
        }
        was_missing = is_missing;
    }
}

fn end(units: &Units, runtime: &Runtime) {
    if let Err(error) = units.tell(&["stop", TARGET]) {
        log(&format!("{error:#}"));
    }
    let _ = units.tell(&[["unset-environment"].as_slice(), &GIVEN, &NAMES].concat());
    runtime.withdraw();
    if runtime.take(LEAVE) {
        log("the player asked for the desktop");
        // By this program and not by the interface: a unit that systemd ends could not finish it.
        let words =
            ["-n", "/usr/lib/gamecore/gamecore-session", "select", "desktop", "--once", "--restart-dm"];
        if let Err(error) = units.pc.must("sudo", &words) {
            log(&format!("the desktop does not open, GameCore comes back: {error:#}"));
        }
    }
}

/// Confirmed by the player in the settings: `backend/src/settings/display.rs`.
#[derive(Deserialize)]
struct Confirmed {
    width: u32,
    height: u32,
    rate: f64,
    #[serde(default)]
    output: String,
}

/// `false`: no screen yet, ask again later.
fn put_mode(data: &Path) -> bool {
    let modes = platform::real().display_modes;
    let state = match modes.state() {
        Ok(Some(state)) => state,
        Ok(None) => return false,
        Err(error) => {
            log(&format!("the screen cannot be asked: {error}"));
            return false;
        }
    };
    let confirmed = fs::read(data.join("config/display.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Confirmed>(&bytes).ok());
    if let Some(mode) = wanted(confirmed.as_ref(), &state.output, &state.modes, state.current.as_ref())
        && let Err(error) = modes.apply(&state.output, mode, false)
    {
        log(&format!("the screen keeps its mode: {error}"));
    }
    true
}

/// Without a choice, Full HD: a 4K TV would make every emulator draw four times as much. `None`: nothing to
/// change, or a mode this screen does not have.
fn wanted<'a>(
    confirmed: Option<&Confirmed>,
    output: &str,
    modes: &'a [DisplayMode],
    current: Option<&DisplayMode>,
) -> Option<&'a DisplayMode> {
    let is_same_rate = |one: f64, other: f64| (one - other).abs() < 0.01;
    // That of another TV says nothing about this one.
    let confirmed = confirmed.filter(|it| it.output.is_empty() || it.output == output);
    let (width, height, rate) =
        confirmed.map_or((1920, 1080, None), |it| (it.width, it.height, Some(it.rate)));
    let fits = |mode: &DisplayMode| {
        mode.width == width && mode.height == height && rate.is_none_or(|rate| is_same_rate(mode.rate, rate))
    };
    if current.is_some_and(fits) {
        return None;
    }
    let of_size = || modes.iter().filter(|mode| fits(mode));
    of_size().max_by(|one, other| one.rate.total_cmp(&other.rate))
}

/// The arrow of the mouse goes after five seconds.
fn hide_pointer() {
    let start = |words: &[&str]| -> Result<()> {
        let mut unclutter = command(Path::new("/usr/bin/unclutter"))?;
        let status = unclutter.args(words).stdin(Stdio::null()).status()?;
        if !status.success() {
            bail!("{status}");
        }
        Ok(())
    };
    if let Err(error) = start(&["--timeout", "5", "--ignore-scrolling", "--fork"]) {
        log(&format!("the arrow of the mouse stays: {error:#}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, rate: f64) -> DisplayMode {
        DisplayMode { width, height, rate, id: None }
    }

    // spec 08 R65
    #[test]
    fn the_confirmed_mode_comes_back_and_full_hd_without_one() {
        let modes = [mode(3840, 2160, 60.0), mode(1920, 1080, 50.0), mode(1920, 1080, 59.94)];
        let current = Some(&modes[0]);
        assert_eq!(wanted(None, "HDMI-1", &modes, current), Some(&modes[2]));
        assert_eq!(wanted(None, "HDMI-1", &modes, Some(&modes[1])), None);
        let confirmed =
            |rate, output: &str| Confirmed { width: 1920, height: 1080, rate, output: output.into() };
        assert_eq!(wanted(Some(&confirmed(50.0, "HDMI-1")), "HDMI-1", &modes, current), Some(&modes[1]));
        assert_eq!(wanted(Some(&confirmed(144.0, "HDMI-1")), "HDMI-1", &modes, current), None);
        assert_eq!(wanted(Some(&confirmed(144.0, "DP-1")), "HDMI-1", &modes, current), Some(&modes[2]));
        assert_eq!(wanted(None, "HDMI-1", &modes[..1], current), None);
    }

    #[test]
    fn the_desktop_opens_after_the_session_and_only_when_the_player_asked() {
        let (folder, pc, fake) = crate::linux::testing::pc();
        let units = Units { pc, folder: folder.path().to_owned() };
        let runtime = Runtime::at(folder.path()).unwrap();
        end(&units, &runtime);
        assert!(!fake.asked().iter().any(|line| line.contains("sudo")));
        runtime.put(LEAVE).unwrap();
        end(&units, &runtime);
        let asked = fake.asked();
        assert_eq!(asked[0], "/usr/bin/systemctl --user stop gamecore-session.target");
        let last = "/usr/bin/sudo -n /usr/lib/gamecore/gamecore-session select desktop --once --restart-dm";
        assert_eq!(asked.last().unwrap(), last);
        assert!(!runtime.has(LEAVE));
    }
}
