//! Windows: usb. Not written yet: every answer is "unavailable".

use std::collections::HashMap;

use crate::{Error, Result, Usb};

#[derive(Default)]
pub struct WindowsUsb;

impl Usb for WindowsUsb {
    fn inventory(&self) -> Result<HashMap<String, String>> {
        Err(Error::Unavailable)
    }

    fn announce_again(&self) -> Result<()> {
        Err(Error::Unavailable)
    }
}
