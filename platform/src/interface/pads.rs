//! Controllers: what one is, what it sends, and the few facts only the system knows. Spec 06 §5.3.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Receiver},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{Result, SdlVersion};

/// Text that is unique while the pad is connected, and sorts in order of connection by its number.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceId(pub String);

impl DeviceId {
    /// `event10` comes after `event2`. spec 06 R7
    pub fn number(&self) -> u64 {
        let digits = self.0.len() - self.0.bytes().rev().take_while(u8::is_ascii_digit).count();
        self.0.get(digits..).and_then(|number| number.parse().ok()).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bus {
    Usb,
    Bluetooth,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    pub percent: u8,
    /// `None`: the system does not say.
    pub charging: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub buttons: u8,
    pub axes: u8,
    pub hats: u8,
}

/// One connected input device, the same on both systems.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadInfo {
    pub device: DeviceId,
    /// As the system gives it.
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    /// `aa:bb:cc:dd:ee:ff`: keeps the player's slot over a reconnection.
    pub address: Option<String>,
    pub bus: Bus,
    pub is_pad: bool,
    pub has_guide: bool,
    /// SDL's GUID, 32 hex digits, name checksum zeroed.
    pub guid: String,
    pub counts: Counts,
    /// Axis values at rest, for the mapping wizard.
    pub rest: Vec<i16>,
    pub path: String,
    pub xinput_slot: Option<u8>,
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PadButton {
    South,
    East,
    West,
    North,
    Select,
    Guide,
    Start,
    L1,
    R1,
    L3,
    R3,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
}

/// What the joystick itself reports, before any mapping: only the wizard reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawInput {
    Button { index: u8, is_down: bool },
    Axis { index: u8, value: i16 },
    Hat { index: u8, value: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadEvent {
    Added,
    Button {
        button: PadButton,
        is_down: bool,
    },
    /// The d-pad comes as buttons, never here.
    Axis {
        axis: PadAxis,
        value: i16,
    },
    /// A pad nothing maps: somebody is there, no more.
    Unmapped {
        is_down: bool,
    },
    Raw(RawInput),
    Gone,
}

impl SdlVersion {
    /// As `gamecore probe-sdl` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sdl2 => "sdl2",
            Self::Sdl3 => "sdl3",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::Sdl2, Self::Sdl3].into_iter().find(|version| version.name() == name)
    }
}

/// "Which pads do you see?", asked to one SDL library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdlQuestion {
    pub version: SdlVersion,
    /// `None`: GameCore's own.
    pub library: Option<PathBuf>,
    /// The mapping file SDL adds to its own. `None` for everything but a name: SDL would repeat the owner's
    /// capture as if it knew the pad.
    pub mappings: Option<PathBuf>,
    /// Whether SDL may read a pad through its own drivers. `None`: as it likes.
    pub hidapi: Option<bool>,
    pub limit: Duration,
}

/// One pad as an SDL library sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdlPad {
    pub vendor: u16,
    pub product: u16,
    /// 32 hex digits, with the checksum of the name when this SDL puts one.
    pub guid: String,
    pub name: String,
    pub path: String,
    pub address: Option<String>,
    /// As this SDL writes it: the address, for a Bluetooth pad. Empty: it has none.
    #[serde(default)]
    pub serial: String,
    pub axes: u8,
    /// The whole mapping line. Empty: this SDL has none.
    pub mapping: String,
    /// The player number this SDL gives it: on Windows the XInput slot of an Xbox pad. SDL3 only.
    #[serde(default)]
    pub number: Option<u8>,
}

/// A pad as Windows' old joystick API (winmm) numbers it. Some emulators read their pads by it alone.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Joystick {
    pub number: u32,
    pub vendor: u16,
    pub product: u16,
    /// As SDL gives it, but for the case of its letters: `XInput#0` for a pad of Windows' Xbox driver.
    pub path: String,
}

/// Reads the pads. One thread for the whole life of the server, the only one that calls SDL.
pub trait PadReader: Send + Sync {
    /// Starts reading. Every event of every pad comes on the one channel. Called again, it gives a new
    /// channel and the former one gets nothing more.
    fn start(&self, facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>>;
    /// In the order of their connection. A snapshot, without asking the system.
    fn pads(&self) -> Vec<PadInfo>;
    fn load_mappings(&self, file: &Path) -> Result<()>;
    /// An error is not an answer about any pad: this SDL could not be asked. Blocks for `limit` at most.
    fn ask_sdl(&self, question: &SdlQuestion) -> Result<Vec<SdlPad>>;
}

/// What the reader cannot know by itself.
pub trait PadFacts: Send + Sync {
    /// Linux: exact, from the kernel. Windows: `None`, the reader's own four bands are used.
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery>;
    /// Linux: the Bluetooth address, which SDL does not give for a pad the kernel drives.
    fn address_of(&self, pad: &PadInfo) -> Option<String>;
    /// Linux: a copy made by a program, or a keyboard that says it has every button.
    fn is_ignored(&self, pad: &PadInfo) -> bool;
    /// The same list for the reader, the probes and the games.
    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)];
    /// For the reader only.
    fn reader_hints(&self) -> &'static [(&'static str, &'static str)];
    /// GameCore's own SDL.
    fn sdl_library(&self, version: SdlVersion) -> PathBuf;
    /// Linux: how many input devices the account may not read, of how many.
    fn refused_devices(&self) -> Option<(usize, usize)>;
    /// Windows: every joystick plugged in, by number. Blocks for `limit` at most.
    fn joysticks(&self, _limit: Duration) -> Result<Vec<Joystick>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 06 R7
    #[test]
    fn devices_sort_by_number() {
        let number = |text: &str| DeviceId(text.to_owned()).number();
        assert!(number("/dev/input/event10") > number("/dev/input/event2"));
        assert_eq!((number("sdl0"), number("sdl"), number("pad12")), (0, 0, 12));
    }
}
