//! The windows of one program, driven from another as a player would with a mouse and a keyboard. For an
//! emulator that offers no other way to lay its screens out, or to open a second player.

use crate::{Place, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrivenWindow {
    pub id: u64,
    pub title: String,
}

/// Whether a text is the one that is looked for: the title of a window, the words of a menu.
pub type Wanted<'a> = &'a dyn Fn(&str) -> bool;

pub trait WindowDriver: Send + Sync {
    /// The TV.
    fn screen(&self) -> Result<Place>;
    /// The windows that may be this process's. Windows: only its own, those it hides too. Linux: all those
    /// shown, for a program in a sandbox starts under another process: the caller knows them by their title.
    fn windows(&self, process: u32) -> Result<Vec<DrivenWindow>>;
    /// The window the player acts on. `None`: none for the moment.
    fn in_front(&self) -> Result<Option<u64>>;
    fn bring_to_front(&self, window: u64) -> Result<()>;
    /// Without a frame, out of full screen.
    fn place(&self, window: u64, at: Place) -> Result<()>;
    fn show(&self, window: u64, is_shown: bool) -> Result<()>;
    fn is_fullscreen(&self, window: u64) -> Result<bool>;
    /// F11, pressed or let go. It must be held until the program has read it.
    fn hold_f11(&self, window: u64, is_down: bool) -> Result<()>;
    /// Opens each menu of `path` and presses the last item. `title`: the title of that window, which on Linux
    /// is how its menus are found. The program needs `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1` there.
    fn press_menu(&self, window: u64, title: Wanted<'_>, path: &[Wanted<'_>]) -> Result<()>;
}
