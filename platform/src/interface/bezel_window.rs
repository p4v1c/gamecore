//! Keeps a game's window under its bezel. Linux only: `Machine::bezel_window` is `None` on Windows.
//! Spec 05 §1.12.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Cancel, Picture, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone)]
pub struct BezelWatch {
    pub classes: Vec<String>,
    /// Where the game's window is put, and kept. `None`: the whole screen.
    pub window: Option<Rect>,
    /// `false`: GameCore is an application on somebody's desktop. The window is asked to be full screen, and
    /// never moved.
    pub is_console: bool,
    pub timeout: Duration,
    /// When to take the pictures the hole is measured on, counted from `Ready`. Empty: none.
    pub samples_at: Vec<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BezelEvent {
    /// Found and placed.
    Ready,
    /// Application mode: the game became, or is no longer, the active window.
    Focus(bool),
    /// The whole window, in its own pixels.
    Sample(Picture),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BezelEnd {
    WindowGone,
    TimedOut,
    /// The game has several windows: nothing was moved, no bezel.
    SeveralWindows,
    Cancelled,
}

pub trait BezelWindow: Send + Sync {
    /// Runs as long as the window lives: give it a thread of its own, not a worker.
    fn watch(
        &self,
        watch: &BezelWatch,
        cancel: &Cancel,
        report: &mut dyn FnMut(BezelEvent),
    ) -> Result<BezelEnd>;
}
