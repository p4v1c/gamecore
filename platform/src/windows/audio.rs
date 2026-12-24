//! Windows: audio. Not written yet: every answer is "unavailable".

use crate::{Audio, AudioLevel, AudioOutput, Error, Result};

#[derive(Default)]
pub struct WindowsAudio;

impl Audio for WindowsAudio {
    fn level(&self) -> Result<AudioLevel> {
        Err(Error::Unavailable)
    }

    fn outputs(&self) -> Result<Vec<AudioOutput>> {
        Err(Error::Unavailable)
    }

    fn set_volume(&self, _percent: u8) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn choose_output(&self, _id: &str) -> Result<()> {
        Err(Error::Unavailable)
    }
}
