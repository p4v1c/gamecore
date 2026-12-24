//! Controllers: what one is, what it sends, and the few facts only the system knows. Spec 06 §5.3.

use std::path::Path;
use std::sync::mpsc::Receiver;

use serde::{Deserialize, Serialize};

use crate::Result;

/// Text that is unique while the pad is connected, and sorts in order of connection by its number.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceId(pub String);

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

/// Reads the pads. One thread for the whole life of the server, the only one that calls SDL.
pub trait PadReader: Send + Sync {
    /// Starts reading. Called once; every event of every pad comes on the one channel.
    fn start(&self, facts: std::sync::Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>>;
    /// A snapshot, without asking the system.
    fn pads(&self) -> Vec<PadInfo>;
    fn load_mappings(&self, file: &Path) -> Result<()>;
}

/// What the reader cannot know by itself.
pub trait PadFacts: Send + Sync {
    /// Linux: exact, from the kernel. Windows: `None`, the reader's own four bands are used.
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery>;
    /// Linux: a copy made by a program, not a pad in somebody's hands.
    fn is_ignored(&self, pad: &PadInfo) -> bool;
    /// The same list for the reader, the probes and the games.
    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)];
}
