//! Windows: game windows. Not written yet: every answer is "unavailable".

use crate::{Cancel, Error, GameWindows, Look, Picture, Present, Result, Tree};

#[derive(Default)]
pub struct WindowsGameWindows;

impl GameWindows for WindowsGameWindows {
    fn present(&self, _tree: &dyn Tree, _how: &Present, _cancel: &Cancel) -> Result<bool> {
        Err(Error::Unavailable)
    }

    fn activate(&self, _tree: &dyn Tree) -> Result<bool> {
        Err(Error::Unavailable)
    }

    fn raise_interface(&self) -> Result<bool> {
        Err(Error::Unavailable)
    }

    fn minimise(&self, _tree: &dyn Tree) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn has_window(&self, _tree: &dyn Tree, _classes: &[String]) -> Look<bool> {
        Look::Unreadable
    }

    fn titles(&self, _tree: &dyn Tree) -> Look<Vec<String>> {
        Look::Unreadable
    }

    fn covers_screen(&self, _tree: &dyn Tree, _classes: &[String]) -> Look<bool> {
        Look::Unreadable
    }

    fn grab(&self, _tree: &dyn Tree, _classes: &[String], _width: u32, _height: u32) -> Look<Picture> {
        Look::Unreadable
    }

    fn release_grabs(&self) {}

    fn park_pointer(&self) -> Result<()> {
        Err(Error::Unavailable)
    }
}
