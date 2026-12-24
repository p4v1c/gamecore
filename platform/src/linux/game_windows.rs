//! Linux: the windows of a game, asked of the window manager. Spec 05 §1.5, §1.7.
//!
//! It is the window manager that works, never the game: a frozen program cannot answer.

mod desk;
mod picture;

use std::{
    collections::HashMap,
    fs,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use x11rb::{protocol::xproto::Window, rust_connection::RustConnection};

use crate::{Cancel, GameWindows, Look, Picture, Place, Present, Result, Tree, area_shown};
use desk::Desk;

/// The interface's own window. The shell gives it this name: another one, and a suspended game stays on top.
const INTERFACE: [&str; 2] = ["gamecore", "gamecore-electron"];
/// Written on the command line of the windows of the shell that are not the interface.
const NOT_THE_INTERFACE: &[u8] = b"--gamecore-";
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// A program that is still making its window loses the request.
const TIMES_ASKED: usize = 10;
const ASK_EVERY: Duration = Duration::from_secs(1);
/// For a window that hid while its program was frozen.
const COMES_BACK: Duration = Duration::from_secs(2);
const COVERED: f64 = 0.95;

#[derive(Default)]
pub struct LinuxGameWindows {
    /// Windows sent through the compositor for the time of a cover, each by its own connection.
    redirected: Mutex<HashMap<Window, RustConnection>>,
}

/// The game's windows, the one on top last. `classes`: those that count although another process made them,
/// as the game a store starts.
fn windows_of(desk: &Desk, tree: &dyn Tree, classes: &[String]) -> Result<Vec<Window>> {
    let pids = tree.process_ids();
    let mut windows = desk.windows()?;
    windows.retain(|window| {
        desk.process_of(*window).is_some_and(|pid| pids.contains(&pid)) || desk.is_of_class(*window, classes)
    });
    Ok(windows)
}

/// `false`: they have no window.
pub fn ask_to_close(pids: &[u32]) -> Result<bool> {
    let desk = Desk::open()?;
    let mut windows = desk.windows()?;
    windows.retain(|window| desk.process_of(*window).is_some_and(|pid| pids.contains(&pid)));
    for window in &windows {
        desk.ask_to_close(*window)?;
    }
    Ok(!windows.is_empty())
}

/// Looks again until something is found, the time is over, or nobody waits any more.
fn wait<T>(
    limit: Duration,
    cancel: &Cancel,
    mut look: impl FnMut() -> Result<Option<T>>,
) -> Result<Option<T>> {
    let end = Instant::now() + limit;
    loop {
        if let Some(found) = look()? {
            return Ok(Some(found));
        }
        if cancel.is_cancelled() || Instant::now() >= end {
            return Ok(None);
        }
        thread::sleep(LOOK_EVERY.min(end.saturating_duration_since(Instant::now())));
    }
}

fn is_frozen(pid: u32) -> bool {
    let stat = fs::read(format!("/proc/{pid}/stat")).unwrap_or_default();
    let state =
        String::from_utf8_lossy(&stat).rsplit_once(')').and_then(|(_, rest)| rest.trim().chars().next());
    state == Some('T')
}

fn is_interface(desk: &Desk, window: Window) -> bool {
    let is_other = |pid| {
        let line = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        line.split(|byte| *byte == 0).any(|word| word.starts_with(NOT_THE_INTERFACE))
    };
    desk.is_of_class(window, &INTERFACE) && !desk.process_of(window).is_some_and(is_other)
}

impl LinuxGameWindows {
    fn look<T>(
        &self,
        tree: &dyn Tree,
        classes: &[String],
        see: impl FnOnce(&Desk, Vec<(Window, Place)>) -> Look<T>,
    ) -> Look<T> {
        let found = Desk::open().and_then(|desk| {
            let windows = windows_of(&desk, tree, classes)?;
            let shown = windows.into_iter().filter_map(|window| Some((window, desk.place(window)?)));
            Ok((shown.collect::<Vec<_>>(), desk))
        });
        match found {
            Err(error) => {
                log::debug!("the windows of the game cannot be read: {error}");
                Look::Unreadable
            }
            Ok((windows, _)) if windows.is_empty() => Look::NotYet,
            Ok((windows, desk)) => see(&desk, windows),
        }
    }
}

impl GameWindows for LinuxGameWindows {
    fn present(&self, tree: &dyn Tree, how: &Present, cancel: &Cancel) -> Result<bool> {
        let desk = Desk::open()?;
        let limit =
            how.fullscreen.as_ref().map_or(how.first_window, |full| how.first_window.max(full.timeout));
        let classes = how.fullscreen.as_ref().map_or(&[][..], |full| &full.classes);
        let window = wait(limit, cancel, || {
            let mut windows = windows_of(&desk, tree, classes)?;
            // A named window is the game: not what its launcher shows before.
            windows.retain(|window| classes.is_empty() || desk.is_of_class(*window, classes));
            Ok(windows.pop())
        })?;
        let Some(window) = window else { return Ok(false) };
        desk.bring_to_front(window)?;
        if how.fullscreen.is_some() {
            for _ in 0..TIMES_ASKED {
                if desk.is_fullscreen(window) || cancel.is_cancelled() {
                    break;
                }
                desk.ask_fullscreen(window, true)?;
                thread::sleep(ASK_EVERY);
            }
        }
        Ok(true)
    }

    fn activate(&self, tree: &dyn Tree) -> Result<bool> {
        let desk = Desk::open()?;
        let found = wait(COMES_BACK, &Cancel::default(), || {
            Ok(Some(windows_of(&desk, tree, &[])?).filter(|windows| !windows.is_empty()))
        })?;
        let Some(windows) = found else { return Ok(false) };
        for window in &windows {
            desk.bring_to_front(*window)?;
        }
        // The window manager may have made it small while it was behind. Several windows are a layout made by
        // the game's launcher (one per screen of the console): full screen on one would hide the others.
        if let [window] = windows[..] {
            desk.ask_fullscreen(window, true)?;
        }
        Ok(true)
    }

    fn raise_interface(&self) -> Result<bool> {
        let desk = Desk::open()?;
        let windows = desk.windows()?;
        let Some(interface) = windows.iter().find(|window| is_interface(&desk, **window)) else {
            return Ok(false);
        };
        // Of two full screen windows some window managers keep the older one on top.
        for window in &windows {
            if desk.is_fullscreen(*window) && desk.process_of(*window).is_some_and(is_frozen) {
                desk.ask_fullscreen(*window, false)?;
            }
        }
        desk.bring_to_front(*interface)?;
        Ok(true)
    }

    fn minimise(&self, _tree: &dyn Tree) -> Result<()> {
        Ok(())
    }

    fn has_window(&self, tree: &dyn Tree, classes: &[String]) -> Look<bool> {
        self.look(tree, classes, |desk, windows| {
            let is_named = |window| classes.is_empty() || desk.is_of_class(window, classes);
            Look::Got(windows.into_iter().any(|(window, _)| is_named(window)))
        })
    }

    fn titles(&self, tree: &dyn Tree) -> Look<Vec<String>> {
        self.look(tree, &[], |desk, windows| {
            Look::Got(windows.into_iter().filter_map(|(window, _)| desk.title(window)).collect())
        })
    }

    fn covers_screen(&self, tree: &dyn Tree, classes: &[String]) -> Look<bool> {
        self.look(tree, classes, |desk, windows| {
            let places: Vec<Place> = windows.into_iter().map(|(_, place)| place).collect();
            Look::Got(area_shown(&places, desk.screen) as f64 >= COVERED * desk.screen.area() as f64)
        })
    }

    fn grab(&self, tree: &dyn Tree, classes: &[String], width: u32, height: u32) -> Look<Picture> {
        self.look(tree, classes, |desk, windows| {
            // Not a dialog nor a tooltip.
            let Some((window, _)) = windows.into_iter().max_by_key(|(_, place)| place.area()) else {
                return Look::NotYet;
            };
            if desk.is_bypassing_compositor(window) && desk.can_redirect() {
                let mut redirected = self.redirected.lock().unwrap_or_else(PoisonError::into_inner);
                if !redirected.contains_key(&window)
                    && let Some(connection) = picture::redirect(window)
                {
                    redirected.insert(window, connection);
                    // Its next frame is the first that can be read.
                    return Look::NotYet;
                }
            }
            picture::grab(desk, window, width, height).map_or(Look::Unreadable, Look::Got)
        })
    }

    fn release_grabs(&self) {
        // Closing a connection undoes what it asked.
        self.redirected.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Out of the picture: the corner, one pixel inside.
    fn park_pointer(&self) -> Result<()> {
        let desk = Desk::open()?;
        desk.move_pointer(desk.screen.right - 1, desk.screen.bottom - 1)
    }
}
