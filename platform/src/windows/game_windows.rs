//! Windows: the windows of a game and of the interface.
//!
//! There is no window manager to ask: the server moves the windows itself. The calls that send a message wait
//! for as long as the window's program hangs, so they are never made on a frozen one.

mod front;
mod picture;
mod window;

use std::{
    thread,
    time::{Duration, Instant},
};

use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

use super::processes::{command_line, every_process, image_name};
use crate::{
    Cancel, Error, Fullscreen, GameWindows, Look, Picture, Place, Present, Result, Tree, area_shown,
};
use window::{RealPixels, Window};

/// The interface: the program of a release, and that of a checkout.
const INTERFACE: [&str; 2] = ["gamecore.exe", "electron.exe"];
/// The browser, Discord and the TV applications are the same program, started with one of these.
const NOT_THE_INTERFACE: &str = "--gamecore-";

const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Chromium's window counts as hidden for some 40 ms while it catches up after a thaw.
const COMES_BACK: Duration = Duration::from_secs(2);
/// An application that resizes itself once its page is loaded undoes the first try.
const TIMES_STRETCHED: usize = 40;
const COVERED: f64 = 0.95;

#[derive(Default)]
pub struct WindowsGameWindows;

/// The windows of the processes, the topmost first.
fn windows_of(pids: &[u32]) -> Vec<Window> {
    let _real = RealPixels::new();
    window::every_window()
        .into_iter()
        .filter(|one| pids.contains(&one.process()) && one.is_a_program())
        .collect()
}

/// Asks each as its close button would. A frozen one reads it when it wakes.
pub fn ask_to_close(pids: &[u32]) -> Result<bool> {
    let windows = windows_of(pids);
    let asked = windows.iter().filter(|window| window.ask_to_close().is_ok()).count();
    if asked == 0 && !windows.is_empty() {
        return Err(Error::other("no window of the game could be asked to close"));
    }
    Ok(asked > 0)
}

/// Those that are the game. A program the pack ignores counts only while it fills the screen: Steam opens a
/// small box of its own before the game, and Big Picture when it has a question.
fn game_windows(tree: &dyn Tree, how: Option<&Fullscreen>) -> Vec<Window> {
    let _real = RealPixels::new();
    let ignore = how.map(|how| how.ignore.as_slice()).unwrap_or_default();
    let is_ignored = |window: &Window| {
        !ignore.is_empty()
            && ignore.iter().any(|name| name.eq_ignore_ascii_case(&image_name(window.process())))
            && !window.fills_its_monitor()
    };
    windows_of(&tree.process_ids()).into_iter().filter(|window| !is_ignored(window)).collect()
}

/// Until the game has a window, or has ended.
fn wait_for_windows(
    tree: &dyn Tree,
    how: Option<&Fullscreen>,
    limit: Duration,
    cancel: &Cancel,
) -> Vec<Window> {
    let end = Instant::now() + limit;
    while Instant::now() < end && !cancel.is_cancelled() {
        let windows = game_windows(tree, how);
        if !windows.is_empty() {
            return windows;
        }
        if !tree.is_alive().unwrap_or(true) {
            break;
        }
        thread::sleep(LOOK_EVERY);
    }
    Vec::new()
}

fn largest(windows: &[Window]) -> Option<Window> {
    windows.iter().copied().max_by_key(|window| window.place().area())
}

impl GameWindows for WindowsGameWindows {
    fn present(&self, tree: &dyn Tree, how: &Present, cancel: &Cancel) -> Result<bool> {
        let fullscreen = how.fullscreen.as_ref();
        let windows = wait_for_windows(tree, fullscreen, how.first_window, cancel);
        let Some(window) = windows.first() else { return Ok(false) };
        if fullscreen.is_some() {
            let _real = RealPixels::new();
            for _ in 0..TIMES_STRETCHED {
                if window.fills_its_monitor() || cancel.is_cancelled() {
                    break;
                }
                // One that hangs would hold this thread.
                if window.answers() {
                    window.stretch();
                }
                thread::sleep(LOOK_EVERY);
            }
        }
        // Frozen meanwhile: the interface has the front.
        if !cancel.is_cancelled() {
            front::bring_to_front(*window);
        }
        Ok(true)
    }

    /// Several windows, one for each screen of the console, keep their layout. The last one raised, on top
    /// before the suspend, gets the keyboard.
    fn activate(&self, tree: &dyn Tree) -> Result<bool> {
        let windows = wait_for_windows(tree, None, COMES_BACK, &Cancel::default());
        Ok(windows.into_iter().rev().map(front::bring_to_front).last().unwrap_or(false))
    }

    fn raise_interface(&self) -> Result<bool> {
        let is_other = |pid: u32| command_line(pid).is_some_and(|line| line.contains(NOT_THE_INTERFACE));
        let ours = every_process().into_iter().filter(|(_, name)| INTERFACE.contains(&name.as_str()));
        let pids: Vec<u32> = ours.map(|(pid, _)| pid).filter(|pid| !is_other(*pid)).collect();
        // None is usual before a freeze: it hides while a game runs, and asks for the front as it comes back.
        Ok(largest(&windows_of(&pids)).is_some_and(front::bring_to_front))
    }

    fn minimise(&self, tree: &dyn Tree) -> Result<()> {
        let windows = windows_of(&tree.process_ids());
        if windows.is_empty() {
            return Ok(());
        }
        for window in &windows {
            window.ask_to_minimise();
        }
        // Nothing minimises a frozen window: it obeys in the instant it runs.
        tree.resume()?;
        let end = Instant::now() + COMES_BACK;
        while Instant::now() < end && !windows.iter().all(|window| window.is_minimised()) {
            thread::sleep(Duration::from_millis(20));
        }
        tree.suspend()
    }

    /// `classes` name windows for Linux: here the job says whose they are.
    fn has_window(&self, tree: &dyn Tree, classes: &[String]) -> Look<bool> {
        let windows = game_windows(tree, None);
        let fits =
            |window: &Window| classes.iter().any(|class| crate::is_class_match(class, &window.class()));
        match windows.is_empty() {
            true => Look::NotYet,
            false => Look::Got(classes.is_empty() || windows.iter().any(fits)),
        }
    }

    fn titles(&self, tree: &dyn Tree) -> Look<Vec<String>> {
        Look::Got(game_windows(tree, None).iter().map(Window::title).collect())
    }

    /// With the windows the game's own windows hold: the touch screen, and those of every other player.
    fn covers_screen(&self, tree: &dyn Tree, _classes: &[String]) -> Look<bool> {
        let _real = RealPixels::new();
        let windows = game_windows(tree, None);
        let Some(main) = largest(&windows) else { return Look::NotYet };
        let is_held =
            |one: &Window| !windows.contains(one) && one.is_visible() && windows.contains(&one.root());
        let held = window::every_window().into_iter().filter(is_held);
        let places: Vec<Place> = windows.iter().copied().chain(held).map(|window| window.place()).collect();
        // A window gone since then has no monitor.
        let Some(screen) = main.monitor() else { return Look::NotYet };
        Look::Got(area_shown(&places, screen) as f64 >= COVERED * screen.area() as f64)
    }

    fn grab(&self, tree: &dyn Tree, _classes: &[String], width: u32, height: u32) -> Look<Picture> {
        let _real = RealPixels::new();
        let Some(window) = largest(&game_windows(tree, None)) else { return Look::NotYet };
        // Reading waits for the window's program, whoever draws it.
        if !window.answers() {
            return Look::NotYet;
        }
        picture::grab(window, width, height).map_or(Look::Unreadable, Look::Got)
    }

    /// Nothing is redirected here.
    fn release_grabs(&self) {}

    /// One pixel of it shows there. Windows keeps it on the screen.
    fn park_pointer(&self) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { SetCursorPos(i32::from(i16::MAX), i32::from(i16::MAX)) }.map_err(Error::other)
    }
}
