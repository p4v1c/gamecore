//! The default sound output, its volume, the choice of another, and the programs that play. Spec 08 §1.9.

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

/// The `sound_id` of the interface's own sounds: they have their volume elsewhere on the page.
pub const INTERFACE_SOUND: &str = "interface";

/// One stream of sound. A program may have several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundStream {
    /// The system's own id: given back unchanged to `set_stream`.
    pub id: String,
    /// What `Launch::sound_id` gave, where the system keeps it with the sound: Linux does.
    pub sound_id: Option<String>,
    /// Whose sound it is, where only that is known: Windows.
    pub process: Option<u32>,
    /// What the program calls itself.
    pub name: String,
    /// Not so, it is silent for now: desktops keep such streams open.
    pub is_playing: bool,
    pub level: AudioLevel,
}

/// `None`: left as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelChange {
    pub percent: Option<u8>,
    pub muted: Option<bool>,
}

pub trait Audio: Send + Sync {
    /// Volume of the default output.
    fn level(&self) -> Result<AudioLevel>;
    /// Outputs that can be chosen now. Never a microphone, never a video sink.
    fn outputs(&self) -> Result<Vec<AudioOutput>>;
    /// Sets the default output's volume. Above zero it also ends a mute: nothing else on the TV could.
    fn set_volume(&self, percent: u8) -> Result<()>;
    fn choose_output(&self, id: &str) -> Result<()>;
    /// Whether the system remembers a level by `sound_id`. Windows files it under the program's file, and the
    /// interface, the browser and Discord are one: Discord muted would start the next interface mute.
    fn keeps_levels(&self) -> bool;
    /// The programs with a sound. Not those that record, nor what only carries the sound of others.
    fn streams(&self) -> Result<Vec<SoundStream>>;
    /// A frozen program may obey only once it runs again. Until then `streams` gives what was asked of it.
    fn set_stream(&self, id: &str, change: LevelChange) -> Result<()>;
}
