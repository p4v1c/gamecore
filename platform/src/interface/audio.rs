//! The default sound output, its volume, and the choice of another. Spec 08 §1.9.

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioLevel {
    /// 0 to 100.
    pub percent: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutput {
    /// The system's own id: given back unchanged to `choose_output`.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub trait Audio: Send + Sync {
    /// Volume of the default output.
    fn level(&self) -> Result<AudioLevel>;
    /// Outputs that can be chosen now. Never a microphone, never a video sink.
    fn outputs(&self) -> Result<Vec<AudioOutput>>;
    /// Sets the default output's volume. Above zero it also ends a mute: nothing else on the TV could.
    fn set_volume(&self, percent: u8) -> Result<()>;
    fn choose_output(&self, id: &str) -> Result<()>;
}
