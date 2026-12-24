//! USB accessories a pack asks for. Spec 08 §1.13.

use std::collections::HashMap;

use crate::Result;

pub trait Usb: Send + Sync {
    /// What is plugged in: `vvvv:pppp` in lower case, and the name the device gives.
    fn inventory(&self) -> Result<HashMap<String, String>>;
    /// Linux: makes the kernel announce the devices again, for a game that only listens after its start.
    fn announce_again(&self) -> Result<()>;
}
