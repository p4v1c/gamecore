//! The windows of a game and of the interface. Spec 05 §1.5, §1.7, §5.3.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{Result, Tree};

/// What the system could say about a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look<T> {
    /// No window yet, or one too busy to answer: ask again.
    NotYet,
    /// It will not be told: stop asking.
    Unreadable,
    Got(T),
}

/// Told to a long wait so that it ends early.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Rows from top to bottom, three bytes a pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fullscreen {
    /// Window classes that count as the game's even outside its processes. Read with `is_class_match`.
    pub classes: Vec<String>,
    pub timeout: Duration,
    /// Windows: programs whose window counts only while it fills the monitor.
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Present {
    /// `None`: the window is brought to the front as it is.
    pub fullscreen: Option<Fullscreen>,
    /// How long the first window is waited for.
    pub first_window: Duration,
}

pub trait GameWindows: Send + Sync {
    /// Waits for the game's first window, makes it full screen when asked, brings it to the front.
    /// `false`: no window came in time.
    fn present(&self, tree: &dyn Tree, how: &Present, cancel: &Cancel) -> Result<bool>;
    /// Brings the game back to the front after a resume.
    fn activate(&self, tree: &dyn Tree) -> Result<bool>;
    /// Brings GameCore's own window to the front.
    fn raise_interface(&self) -> Result<bool>;
    /// Before the desktop is shown. Linux: nothing to do.
    fn minimise(&self, tree: &dyn Tree) -> Result<()>;
    fn has_window(&self, tree: &dyn Tree, classes: &[String]) -> Look<bool>;
    fn titles(&self, tree: &dyn Tree) -> Look<Vec<String>>;
    /// Whether the union of the game's windows covers 95 % of the screen.
    fn covers_screen(&self, tree: &dyn Tree, classes: &[String]) -> Look<bool>;
    /// The biggest window of the game, scaled down to `width` by `height`.
    fn grab(&self, tree: &dyn Tree, classes: &[String], width: u32, height: u32) -> Look<Picture>;
    /// Gives back what `grab` had to redirect. Called once at the end of a cover.
    fn release_grabs(&self);
    /// Out of the way, in the bottom right corner.
    fn park_pointer(&self) -> Result<()>;
}

/// Whether a window class fits a pattern of a pack: case ignored, `*` and `?` allowed.
pub fn is_class_match(pattern: &str, class: &str) -> bool {
    fn fits(pattern: &[char], text: &[char]) -> bool {
        match pattern.split_first() {
            None => text.is_empty(),
            Some(('*', rest)) => (0..=text.len()).any(|cut| text.get(cut..).is_some_and(|t| fits(rest, t))),
            Some((wanted, rest)) => text
                .split_first()
                .is_some_and(|(first, tail)| (*wanted == '?' || wanted == first) && fits(rest, tail)),
        }
    }
    let letters = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
    fits(&letters(pattern), &letters(class))
}

#[cfg(test)]
mod tests {
    use super::is_class_match;

    #[test]
    fn classes_match_without_case_and_with_wildcards() {
        assert!(is_class_match("RetroArch", "retroarch"));
        assert!(is_class_match("steam_app_*", "steam_app_42"));
        assert!(is_class_match("game?.exe", "Game1.exe"));
        assert!(!is_class_match("retroarch", "retroarch-qt"));
        assert!(!is_class_match("game?", "game"));
    }
}
