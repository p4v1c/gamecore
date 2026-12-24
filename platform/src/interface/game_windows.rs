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
    /// Linux waits for one of them, and makes nothing full screen without a class to look for.
    pub classes: Vec<String>,
    /// Windows: programs whose window counts only while it fills the monitor.
    pub ignore: Vec<String>,
}

impl Fullscreen {
    /// Whether a window of this program is the game. Steam opens a small box of its own before the game, and
    /// Big Picture when it has a question.
    pub fn is_game(&self, program: &str, fills_monitor: impl FnOnce() -> bool) -> bool {
        !self.ignore.iter().any(|name| name.eq_ignore_ascii_case(program)) || fills_monitor()
    }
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
    fn activate(&self, tree: &dyn Tree, how: &Fullscreen) -> Result<bool>;
    /// Brings GameCore's own window to the front.
    fn raise_interface(&self) -> Result<bool>;
    /// Out of the desktop's way, for a suspended game: woken for an instant, or its window would not obey.
    /// Linux: nothing to do.
    fn minimise(&self, tree: &dyn Tree) -> Result<()>;
    /// Linux: a window of one of the classes; of the game's processes when there is none. Windows: any window
    /// of the game, for the packs name classes of X11.
    fn has_window(&self, tree: &dyn Tree, how: &Fullscreen) -> Look<bool>;
    fn titles(&self, tree: &dyn Tree, how: &Fullscreen) -> Look<Vec<String>>;
    /// Whether the union of the game's windows covers 95 % of the screen.
    fn covers_screen(&self, tree: &dyn Tree, how: &Fullscreen) -> Look<bool>;
    /// The biggest window of the game, scaled down to `width` by `height`.
    fn grab(&self, tree: &dyn Tree, how: &Fullscreen, width: u32, height: u32) -> Look<Picture>;
    /// Gives back what `grab` had to redirect. Called once at the end of a cover.
    fn release_grabs(&self);
    /// Out of the way, in the bottom right corner.
    fn park_pointer(&self) -> Result<()>;
}

/// Where a window is on the screen, in pixels, by its edges. `right` and `bottom` are the first ones outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Place {
    pub fn area(&self) -> i64 {
        i64::from(self.right - self.left).max(0) * i64::from(self.bottom - self.top).max(0)
    }

    fn within(&self, screen: Self) -> Self {
        Self {
            left: self.left.max(screen.left),
            top: self.top.max(screen.top),
            right: self.right.min(screen.right),
            bottom: self.bottom.min(screen.bottom),
        }
    }
}

/// How many pixels of the screen the windows cover together. Two that overlap count once.
pub fn area_shown(windows: &[Place], screen: Place) -> i64 {
    let windows: Vec<Place> =
        windows.iter().map(|window| window.within(screen)).filter(|window| window.area() > 0).collect();
    let mut edges: Vec<i32> = windows.iter().flat_map(|window| [window.left, window.right]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut area = 0;
    for (left, right) in edges.iter().zip(edges.iter().skip(1)) {
        // The windows that cross this column, from the top.
        let mut column: Vec<_> =
            windows.iter().filter(|one| one.left <= *left && one.right >= *right).collect();
        column.sort_by_key(|window| window.top);
        let (mut height, mut reached) = (0, screen.top);
        for window in column {
            height += i64::from((window.bottom - window.top.max(reached)).max(0));
            reached = reached.max(window.bottom);
        }
        area += height * i64::from(right - left);
    }
    area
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
    use super::*;

    #[test]
    fn classes_match_without_case_and_with_wildcards() {
        assert!(is_class_match("RetroArch", "retroarch"));
        assert!(is_class_match("steam_app_*", "steam_app_42"));
        assert!(is_class_match("game?.exe", "Game1.exe"));
        assert!(!is_class_match("retroarch", "retroarch-qt"));
        assert!(!is_class_match("game?", "game"));
    }

    // spec 05 R56
    #[test]
    fn the_box_of_a_store_is_the_game_only_when_it_fills_the_screen() {
        let how = Fullscreen { ignore: vec!["Steam.exe".into()], ..Fullscreen::default() };
        assert!(!how.is_game("steam.exe", || false));
        assert!(how.is_game("steam.exe", || true));
        assert!(how.is_game("game.exe", || false));
    }

    // spec 05 R48
    #[test]
    fn windows_that_overlap_count_once_and_only_on_the_screen() {
        let at = |left, top, right, bottom| Place { left, top, right, bottom };
        let screen = at(0, 0, 100, 100);
        assert_eq!(area_shown(&[], screen), 0);
        assert_eq!(area_shown(&[screen, screen], screen), 10_000);
        assert_eq!(area_shown(&[at(0, 0, 50, 100), at(50, 0, 100, 100)], screen), 10_000);
        assert_eq!(area_shown(&[at(0, 0, 60, 60), at(40, 40, 100, 100)], screen), 2 * 3600 - 400);
        assert_eq!(area_shown(&[at(-50, -50, 50, 50), at(200, 0, 300, 100)], screen), 2500);
        // One inside another, and a third below both.
        assert_eq!(area_shown(&[at(0, 0, 100, 50), at(10, 10, 20, 20), at(0, 60, 100, 100)], screen), 9000);
    }
}
