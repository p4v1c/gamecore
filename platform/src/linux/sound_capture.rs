//! Linux: sound capture. Not written yet: every answer is "unavailable".

use std::io::Write;

use crate::{Error, Result, SoundCapture};

#[derive(Default)]
pub struct LinuxSoundCapture;

impl SoundCapture for LinuxSoundCapture {
    fn record(&self, _own: u32, _out: &mut dyn Write) -> Result<()> {
        Err(Error::Unavailable)
    }
}
