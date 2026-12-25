//! Linux: finds the window of a game, keeps it under its bezel and says when it goes. Spec 05 §1.12.

mod desk;
#[cfg(test)]
mod tests;

use std::time::Duration;

use crate::{BezelEnd, BezelEvent, BezelWatch, BezelWindow, Cancel, Picture, Rect, Result};
use desk::X11Desk;

const LOOK_EVERY: Duration = Duration::from_millis(500);
/// A window that has just come still changes its own size.
const SETTLES: Duration = Duration::from_millis(500);
/// For the window manager to do what it was asked.
const OBEYS: Duration = Duration::from_millis(200);
const TURN: Duration = Duration::from_millis(100);
/// RetroArch opens a second window for up to half a second at its start.
const PASSES: Duration = Duration::from_secs(1);
/// Counting the windows reads the whole list, and a window manager needs time to obey: once a second.
const TURNS_A_SECOND: u32 = 10;
/// Focus passes through other windows for a moment at a start or a resume.
const TURNS_AWAY: u32 = 3;

/// What is asked of the display. The tests have one without a screen.
trait Desk {
    /// The windows of these classes, without dialogs nor those of a suspended game.
    fn windows_of(&self, classes: &[String]) -> Result<Vec<u32>>;
    /// The classes of all windows, for the log.
    fn classes_shown(&self) -> Vec<String>;
    fn is_active(&self, classes: &[String]) -> Result<bool>;
    /// `None`: the window is gone.
    fn place(&self, window: u32) -> Result<Option<Rect>>;
    fn screen(&self) -> Result<Rect>;
    /// Out of full screen, without decorations, there.
    fn put(&self, window: u32, at: Rect) -> Result<()>;
    fn ask_fullscreen(&self, window: u32) -> Result<()>;
    /// Lets the window be read under what covers it.
    fn uncover(&self, window: u32) -> Result<()>;
    fn picture(&self, window: u32) -> Result<Picture>;
    fn wait(&self, time: Duration);
}

#[derive(Default)]
pub struct LinuxBezelWindow;

impl BezelWindow for LinuxBezelWindow {
    fn watch(
        &self,
        watch: &BezelWatch,
        cancel: &Cancel,
        report: &mut dyn FnMut(BezelEvent),
    ) -> Result<BezelEnd> {
        follow(&X11Desk::open()?, watch, cancel, report)
    }
}

fn follow(
    desk: &dyn Desk,
    watch: &BezelWatch,
    cancel: &Cancel,
    report: &mut dyn FnMut(BezelEvent),
) -> Result<BezelEnd> {
    if !is_there(desk, watch, cancel)? {
        if cancel.is_cancelled() {
            return Ok(BezelEnd::Cancelled);
        }
        log::info!("no window of {:?} for a bezel, only {:?}", watch.classes, desk.classes_shown());
        return Ok(BezelEnd::TimedOut);
    }
    desk.wait(SETTLES);
    // Asked again: the first one may have been a start screen that is gone already.
    let window = match lasting_windows(desk, watch, cancel)?[..] {
        [] => return Ok(BezelEnd::WindowGone),
        [window] => window,
        // Before the first move: several windows are a layout made by the game's launcher.
        _ => return Ok(BezelEnd::SeveralWindows),
    };
    // Full screen rather than put on the whole of it: a window manager keeps an ordinary window off its panel,
    // and the panel would show through the hole.
    let kept_at = watch.window.filter(|_| watch.is_console);
    match kept_at {
        Some(at) => desk.put(window, at)?,
        None => desk.ask_fullscreen(window)?,
    }
    if !watch.samples_at.is_empty()
        && let Err(error) = desk.uncover(window)
    {
        log::debug!("the game may be read with its bezel over it: {error}");
    }
    desk.wait(OBEYS);
    report(BezelEvent::Ready);

    let mut samples = watch.samples_at.iter().peekable();
    let mut turns_away = 0;
    for turn in 1_u32.. {
        if cancel.is_cancelled() {
            break;
        }
        let Some(place) = desk.place(window)? else { return Ok(BezelEnd::WindowGone) };
        let is_second = turn.is_multiple_of(TURNS_A_SECOND);
        if is_second && lasting_windows(desk, watch, cancel)?.len() > 1 {
            return Ok(BezelEnd::SeveralWindows);
        }
        if let Some(at) = kept_at {
            if place != at {
                desk.put(window, at)?;
            }
        } else if watch.is_console {
            if is_second && place != desk.screen()? {
                desk.ask_fullscreen(window)?;
            }
        } else if desk.is_active(&watch.classes)? {
            if turns_away >= TURNS_AWAY {
                report(BezelEvent::Focus(true));
            }
            turns_away = 0;
        } else {
            turns_away += 1;
            if turns_away == TURNS_AWAY {
                report(BezelEvent::Focus(false));
            }
        }
        if samples.next_if(|at| **at <= TURN * (turn - 1)).is_some() {
            match desk.picture(window) {
                Ok(picture) => report(BezelEvent::Sample(picture)),
                Err(error) => log::debug!("the picture of the game cannot be read: {error}"),
            }
        }
        desk.wait(TURN);
    }
    Ok(BezelEnd::Cancelled)
}

/// Several windows only when they stay: a layout made by the game's launcher does.
fn lasting_windows(desk: &dyn Desk, watch: &BezelWatch, cancel: &Cancel) -> Result<Vec<u32>> {
    let mut waited = Duration::ZERO;
    loop {
        let windows = desk.windows_of(&watch.classes)?;
        if windows.len() < 2 || waited >= PASSES || cancel.is_cancelled() {
            return Ok(windows);
        }
        desk.wait(TURN);
        waited += TURN;
    }
}

/// Waits for a window of the game.
fn is_there(desk: &dyn Desk, watch: &BezelWatch, cancel: &Cancel) -> Result<bool> {
    let mut waited = Duration::ZERO;
    while !cancel.is_cancelled() {
        if !desk.windows_of(&watch.classes)?.is_empty() {
            return Ok(true);
        }
        if waited >= watch.timeout {
            break;
        }
        desk.wait(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    Ok(false)
}
