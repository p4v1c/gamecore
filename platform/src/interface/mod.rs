//! What a system must offer: one file per concern, the same file names in `linux/`, `windows/` and `fake/`.
//!
//! Every method may block and has a time limit of its own. The backend calls them on its workers.
//! "Could not tell" is an `Err`, a `None` or a `Look`, never `false` or an empty list.

mod audio;
mod bezel_window;
mod bluetooth;
mod desktop_access;
mod disks;
mod display_modes;
mod game_windows;
mod installers;
mod packages;
mod pads;
mod ports;
mod power;
mod processes;
mod programs;
mod screen;
mod session_tools;
mod sleep;
mod sound_capture;
mod stylus;
mod usb;
mod wifi;
mod window_driver;

pub use audio::*;
pub use bezel_window::*;
pub use bluetooth::*;
pub use desktop_access::*;
pub use disks::*;
pub use display_modes::*;
pub use game_windows::*;
pub use installers::*;
pub use packages::*;
pub use pads::*;
pub use ports::*;
pub use power::*;
pub use processes::*;
pub use programs::*;
pub use screen::*;
pub use session_tools::*;
pub use sleep::*;
pub use sound_capture::*;
pub use stylus::*;
pub use usb::*;
pub use wifi::*;
pub use window_driver::*;
