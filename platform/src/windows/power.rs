//! Windows: power. Not written yet: every answer is "unavailable".

use crate::{Error, Power, Result};

#[derive(Default)]
pub struct WindowsPower;

impl Power for WindowsPower {
    fn shut_down(&self, _force: bool) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn restart(&self, _force: bool) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn leave_to_desktop(&self) -> Result<()> {
        Err(Error::Unavailable)
    }
}
