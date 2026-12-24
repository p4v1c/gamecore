//! Linux: "unavailable". The shell takes the sound from PipeWire itself (electron/discord/pipewire-sound.js), and
//! never asks for this one. docs/architecture/discord.md

use std::io::Write;

use crate::{Error, Result, SoundCapture};

#[derive(Default)]
pub struct LinuxSoundCapture;

impl SoundCapture for LinuxSoundCapture {
    fn record(&self, _own: u32, _out: &mut dyn Write) -> Result<()> {
        Err(Error::Unavailable)
    }
}
