//! Only notes what was asked.

use std::sync::Arc;

use super::controls::Controls;
use crate::{Power, Result};

pub struct FakePower {
    controls: Arc<Controls>,
}

impl FakePower {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Power for FakePower {
    fn shut_down(&self, force: bool) -> Result<()> {
        self.controls.act("power", format!("shut down, force {force}"))
    }

    fn restart(&self, force: bool) -> Result<()> {
        self.controls.act("power", format!("restart, force {force}"))
    }

    fn leave_to_desktop(&self) -> Result<()> {
        self.controls.act("power", "leave to desktop")
    }
}
