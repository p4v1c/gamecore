//! A window that is there at once and stays until the watch is cancelled.

use std::{sync::Arc, thread, time::Duration};

use super::controls::Controls;
use crate::{BezelEnd, BezelEvent, BezelWatch, BezelWindow, Cancel, Result};

pub struct FakeBezelWindow {
    controls: Arc<Controls>,
}

impl FakeBezelWindow {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl BezelWindow for FakeBezelWindow {
    fn watch(
        &self,
        watch: &BezelWatch,
        cancel: &Cancel,
        report: &mut dyn FnMut(BezelEvent),
    ) -> Result<BezelEnd> {
        self.controls.act("bezel_window", format!("watch {}", watch.classes.join(" ")))?;
        report(BezelEvent::Ready);
        while !cancel.is_cancelled() {
            thread::sleep(Duration::from_millis(20));
        }
        Ok(BezelEnd::Cancelled)
    }
}
