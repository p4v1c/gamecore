//! Windows: display modes. Not written yet: every answer is "unavailable".

use crate::{DisplayMode, DisplayModes, DisplayState, Error, Result};

#[derive(Default)]
pub struct WindowsDisplayModes;

impl DisplayModes for WindowsDisplayModes {
    fn state(&self) -> Result<Option<DisplayState>> {
        Err(Error::Unavailable)
    }

    fn apply(&self, _output: &str, _mode: &DisplayMode, _keep: bool) -> Result<()> {
        Err(Error::Unavailable)
    }
}
