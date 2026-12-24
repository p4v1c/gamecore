//! Silence.

use std::{io::Write, sync::Arc};

use super::controls::Controls;
use crate::{Result, SoundCapture};

pub struct FakeSoundCapture {
    controls: Arc<Controls>,
}

impl FakeSoundCapture {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl SoundCapture for FakeSoundCapture {
    /// One second, then the end: a real one stops only when `out` refuses.
    fn record(&self, own: u32, out: &mut dyn Write) -> Result<()> {
        self.controls.act("sound_capture", format!("record without {own}"))?;
        const SECOND: usize = 48_000 * 2 * 2;
        Ok(out.write_all(&vec![0; SECOND])?)
    }
}
