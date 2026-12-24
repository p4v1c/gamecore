//! Linux: bezel window. Not written yet: every answer is "unavailable".

use crate::{BezelEnd, BezelEvent, BezelWatch, BezelWindow, Cancel, Error, Result};

#[derive(Default)]
pub struct LinuxBezelWindow;

impl BezelWindow for LinuxBezelWindow {
    fn watch(
        &self,
        _watch: &BezelWatch,
        _cancel: &Cancel,
        _report: &mut dyn FnMut(BezelEvent),
    ) -> Result<BezelEnd> {
        Err(Error::Unavailable)
    }
}
