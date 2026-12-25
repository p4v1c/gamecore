//! No mouse is there. Every finger and arrow is noted.

use std::{sync::Arc, thread, time::Duration};

use super::controls::Controls;
use crate::{MouseEvent, Place, Result, Stylus, StylusDesk};

pub struct FakeStylus {
    controls: Arc<Controls>,
}

impl FakeStylus {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Stylus for FakeStylus {
    fn open(&self, _screen: Place) -> Result<Box<dyn StylusDesk>> {
        self.controls.act("stylus", "open")?;
        Ok(Box::new(FakeDesk(self.controls.clone())))
    }
}

struct FakeDesk(Arc<Controls>);

impl StylusDesk for FakeDesk {
    fn mice(&mut self, limit: Duration) -> Result<Vec<MouseEvent>> {
        thread::sleep(limit);
        Ok(Vec::new())
    }

    fn hold_mice(&mut self, is_held: bool) -> Result<()> {
        self.0.act("stylus", if is_held { "hold mice" } else { "give mice back" })
    }

    fn touch(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        self.0.act("stylus", format!("touch {player} {at:?}"))
    }

    fn arrow(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        self.0.act("stylus", format!("arrow {player} {at:?}"))
    }
}
