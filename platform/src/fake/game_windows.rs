//! Every living game has one window that fills the screen and is painted.
//! `POST /api/dev/no-window {"noWindow": true}`: the next games show none.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::controls::Controls;
use crate::{Cancel, Fullscreen, GameWindows, Look, Picture, Present, Result, Tree};

pub struct FakeGameWindows {
    controls: Arc<Controls>,
    has_no_window: Arc<AtomicBool>,
}

impl FakeGameWindows {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let has_no_window = Arc::new(AtomicBool::new(false));
        let state = has_no_window.clone();
        controls.on("no-window", serde_json::json!({"noWindow": true}), move |body| {
            state.store(body["noWindow"] != false, Ordering::SeqCst);
            Ok(())
        });
        Self { controls: controls.clone(), has_no_window }
    }

    fn look<T>(&self, tree: &dyn Tree, seen: impl FnOnce() -> T) -> Look<T> {
        match tree.is_alive() {
            Ok(true) if self.has_no_window.load(Ordering::SeqCst) => Look::NotYet,
            Ok(true) => Look::Got(seen()),
            _ => Look::Unreadable,
        }
    }
}

impl GameWindows for FakeGameWindows {
    fn present(&self, tree: &dyn Tree, how: &Present, cancel: &Cancel) -> Result<bool> {
        self.controls.act("game_windows", "present")?;
        let end = Instant::now() + how.first_window;
        while !cancel.is_cancelled() && Instant::now() < end {
            if self.look(tree, || ()) == Look::Got(()) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(false)
    }

    fn activate(&self, _tree: &dyn Tree, _how: &Fullscreen) -> Result<bool> {
        self.controls.act("game_windows", "activate")?;
        Ok(true)
    }

    fn raise_interface(&self) -> Result<bool> {
        self.controls.act("game_windows", "raise interface")?;
        Ok(true)
    }

    fn minimise(&self, _tree: &dyn Tree) -> Result<()> {
        self.controls.act("game_windows", "minimise")
    }

    fn has_window(&self, tree: &dyn Tree, _how: &Fullscreen) -> Look<bool> {
        self.look(tree, || true)
    }

    fn titles(&self, tree: &dyn Tree, _how: &Fullscreen) -> Look<Vec<String>> {
        self.look(tree, || vec!["Fake game".to_owned()])
    }

    fn covers_screen(&self, tree: &dyn Tree, _how: &Fullscreen) -> Look<bool> {
        self.look(tree, || true)
    }

    fn grab(&self, tree: &dyn Tree, _how: &Fullscreen, width: u32, height: u32) -> Look<Picture> {
        /// A gradient: neither black nor one flat colour.
        fn shade(at: usize) -> u8 {
            (at % 200) as u8 + 40
        }
        let bytes = width as usize * height as usize * 3;
        self.look(tree, || Picture { width, height, rgb: (0..bytes).map(shade).collect() })
    }

    fn release_grabs(&self) {}

    fn park_pointer(&self) -> Result<()> {
        self.controls.act("game_windows", "park pointer")
    }
}
