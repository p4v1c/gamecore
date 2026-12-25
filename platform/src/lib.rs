//! All the code of GameCore that talks to an operating system.
//!
//! `interface/` says what a system must offer. `linux/`, `windows/` and `fake/` answer, one file per concern
//! under the same name. The backend holds one `Machine` and never asks which system it runs on: what differs
//! is data, in `Capabilities`.

mod agreements;
mod command;
mod crash;
mod error;
pub mod files;
mod interface;
pub mod roots;
pub mod sdl;
pub mod supervisor;
mod terminal;

#[cfg(feature = "fake")]
pub mod fake;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::sync::Arc;

use serde::Serialize;

pub use agreements::{is_addon_name, version_key};
pub use command::{Answer, ask};
pub use crash::crash_point;
pub use error::{Error, Result};
pub use interface::*;
pub use terminal::{HiddenTyping, hide_typing};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Windows,
}

/// What this PC can do. Sent to the interface, which never tests the system's name to hide a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Sent apart, as `platform`: only to choose a sentence.
    #[serde(skip)]
    pub system: Os,
    pub bezels: bool,
    pub rest_mode: bool,
    pub wifi: bool,
    /// Whether there is a desktop to leave for.
    pub desktop: bool,
}

/// One PC. Every field is one file of `interface/`.
#[derive(Clone)]
pub struct Machine {
    pub audio: Arc<dyn Audio>,
    /// `None` on Windows.
    pub bezel_window: Option<Arc<dyn BezelWindow>>,
    pub bluetooth: Arc<dyn Bluetooth>,
    pub desktop_access: Arc<dyn DesktopAccess>,
    pub disks: Arc<dyn Disks>,
    pub display_modes: Arc<dyn DisplayModes>,
    pub game_windows: Arc<dyn GameWindows>,
    pub installers: Arc<dyn Installers>,
    pub packages: Arc<dyn Packages>,
    pub pad_facts: Arc<dyn PadFacts>,
    pub pad_reader: Arc<dyn PadReader>,
    pub ports: Arc<dyn Ports>,
    pub power: Arc<dyn Power>,
    pub processes: Arc<dyn Processes>,
    pub programs: Arc<dyn Programs>,
    pub screen: Arc<dyn Screen>,
    pub session_tools: Arc<dyn SessionTools>,
    pub sleep: Arc<dyn Sleep>,
    pub sound_capture: Arc<dyn SoundCapture>,
    pub stylus: Arc<dyn Stylus>,
    pub usb: Arc<dyn Usb>,
    pub wifi: Arc<dyn Wifi>,
    pub window_driver: Arc<dyn WindowDriver>,

    pub computer_name: String,
    pub capabilities: Capabilities,
    /// What tests and `/api/dev/*` use to make things happen. `None` on a real PC.
    #[cfg(feature = "fake")]
    pub fake: Option<Arc<fake::Controls>>,
}

/// The PC this program runs on.
pub fn real() -> Machine {
    #[cfg(target_os = "linux")]
    return linux::machine();
    #[cfg(windows)]
    return windows::machine();
}

/// For `gamecore probe-joysticks`: Windows' joysticks, asked in this process, which must end afterwards.
pub fn probe_joysticks() -> Result<Vec<Joystick>> {
    #[cfg(windows)]
    return windows::joysticks::probe();
    #[cfg(not(windows))]
    Ok(Vec::new())
}

/// A PC that answers like a real one and touches nothing outside `sandbox`.
#[cfg(feature = "fake")]
pub fn fake(sandbox: &std::path::Path, as_system: Os) -> Machine {
    fake::machine(sandbox, as_system)
}
