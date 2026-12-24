//! `gamecore-session shell`: the shell of a console, in the place of Explorer. Winlogon starts it at the sign-in,
//! without the rights of an administrator.
//!
//! It keeps the screen black under GameCore, keeps the session running, and starts Explorer when the session
//! opens the desktop.

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;

use super::{
    SESSION_MUTEX,
    desktop_trip::{EXPLORER_LIMIT, Trip, start_program},
    logs,
};
use crate::{
    server::wait,
    windows::{
        steps::{
            kiosk_shell::{EXPLORER, text_of},
            session_task,
        },
        win32::{
            blank_window::{self, Look, Place},
            screen::{self, ACCESSIBILITY_KEYS},
            signals::{self, Mutex, Signal},
            tasks,
            token::is_administrator,
        },
    },
};

pub const SHELL_MUTEX: &str = r"Local\GameCoreShell";
pub const DESKTOP_EVENT: &str = r"Local\GameCoreShellDesktop";
/// Winlogon's own: "Welcome" stays until the shell sets it, or for 30 s. Not documented.
const WELCOME_EVENT: &str = "ShellDesktopSwitchEvent";
const POLL: Duration = Duration::from_secs(2);
/// A session that starts and dies is not started in a loop.
const SESSION_EVERY: Duration = Duration::from_secs(30);

/// Without Explorer Windows 11 paints the bare desktop dark grey, whatever its colour and wallpaper are
/// (measured on build 26300): that grey filled the screen until the interface came.
const BACKDROP: Look =
    Look { class: "GameCoreBackdrop", place: Place::Under, text: None, tick: Duration::from_secs(1) };

fn log_file() -> std::path::PathBuf {
    // It cannot read `session.env`, and does not know the folder of the games.
    let folder = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, Into::into);
    folder.join(r"GameCore\shell.log")
}

/// Black on every screen before this comes back. The window stays, and makes way for Explorer by itself, whose
/// icons it would cover.
fn show_backdrop() {
    let (painted, is_painted) = mpsc::channel();
    thread::spawn(move || {
        let shown = blank_window::run(&BACKDROP, move |window| {
            if screen::has_taskbar() {
                window.hide();
            } else {
                window.cover();
                window.paint();
            }
            let _ = painted.send(());
        });
        if let Err(error) = shown {
            log::warn!("no black desktop: {error:#}");
        }
    });
    let _ = is_painted.recv_timeout(POLL);
}

const IS_USED: u32 = 0x1;
/// "Its shortcut works", "it asks first".
const SHORTCUT: u32 = 0x4 | 0x8;

/// Five times Shift asks no question over a game. Whoever uses that help keeps it as it is.
fn without_shortcut(flags: u32) -> u32 {
    if flags & IS_USED == 0 { flags & !SHORTCUT } else { flags }
}

/// What a player sees without Explorer: black, no pointer, and nothing Windows may ask.
fn make_a_console() {
    screen::make_plain();
    for aid in &ACCESSIBILITY_KEYS {
        if let Err(error) = aid.change(without_shortcut) {
            log::warn!("{}: {error:#}", aid.key);
        }
    }
}

/// The player's own again, from the profile, which nothing above has changed.
fn give_the_desktop_back() {
    let read = |key: &str, name| text_of(key, name).ok().flatten();
    screen::set_wallpaper(&read(r"HKCU:\Control Panel\Desktop", "Wallpaper").unwrap_or_default());
    for aid in &ACCESSIBILITY_KEYS {
        let saved = read(&format!(r"HKCU:\Control Panel\Accessibility\{}", aid.key), "Flags");
        if let Some(saved) = saved.and_then(|flags| flags.parse().ok()) {
            let _ = aid.change(|_| saved);
        }
    }
}

/// When the session may be started again.
#[derive(Default)]
struct Keeper {
    next: Option<Instant>,
}

impl Keeper {
    fn should_start(&mut self, now: Instant, is_ending: bool, is_running: bool) -> bool {
        if is_ending || is_running || self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.next = Some(now + SESSION_EVERY);
        true
    }

    fn keep(&mut self) {
        if self.should_start(Instant::now(), screen::is_ending(), signals::is_held(SESSION_MUTEX)) {
            match tasks::run(session_task::SESSION) {
                Ok(true) => log::info!("session started"),
                Ok(false) => log::error!("there is no task {}", session_task::SESSION),
                Err(error) => log::error!("{error:#}"),
            }
        }
    }
}

pub fn run() -> Result<()> {
    logs::start(&log_file());
    let Some(_alone) = Mutex::take(SHELL_MUTEX)? else {
        log::info!("a shell runs already in this session");
        return Ok(());
    };
    log::info!("shell started");
    let desktop = Signal::create(DESKTOP_EVENT)?;
    show_backdrop();
    make_a_console();
    let was_waiting = signals::send(WELCOME_EVENT);
    log::info!("the welcome screen {}", if was_waiting { "ends" } else { "did not wait" });
    let mut keeper = Keeper::default();
    keeper.keep();
    let mut is_desktop_open = false;
    loop {
        if desktop.heard(POLL) {
            log::info!("Explorer starts");
            if let Err(error) = start_program(EXPLORER) {
                log::error!("{error:#}");
            }
            // It comes up without a wallpaper that was set before.
            wait(EXPLORER_LIMIT, screen::has_taskbar);
            give_the_desktop_back();
            is_desktop_open = true;
        } else if is_desktop_open && !screen::has_taskbar() {
            is_desktop_open = false;
            make_a_console();
        }
        keeper.keep();
    }
}

/// The way out when nothing else works: Ctrl+Alt+Del, Task Manager, Run new task, `gamecore-session desktop`, with
/// "administrative privileges" ticked, as only an administrator may point the shell at Explorer. Without them it
/// is a window of folders.
pub fn open_desktop_now() -> Result<()> {
    logs::start(&log_file());
    if !is_administrator() {
        return start_program(EXPLORER);
    }
    Trip::real().open_alone().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R59
    #[test]
    fn no_session_is_started_while_windows_signs_out_nor_in_a_loop() {
        let (mut keeper, now) = (Keeper::default(), Instant::now());
        assert!(!keeper.should_start(now, true, false));
        assert!(!keeper.should_start(now, false, true));
        assert!(keeper.should_start(now, false, false));
        assert!(!keeper.should_start(now + POLL, false, false));
        assert!(keeper.should_start(now + SESSION_EVERY, false, false));
    }

    #[test]
    fn a_help_that_is_used_keeps_its_shortcut() {
        assert_eq!(without_shortcut(0x1FE), 0x1FE & !0xC);
        assert_eq!(without_shortcut(0x1FF), 0x1FF);
    }
}
