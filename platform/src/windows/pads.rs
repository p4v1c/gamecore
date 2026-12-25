//! Windows knows nothing of a pad that SDL does not say. What is here is how SDL must read them, and where
//! GameCore's own copies are. Port of the Python `platform/gamepads.py`. Spec 06 §1.1.

use std::{path::PathBuf, time::Duration};

use super::joysticks;
use crate::{Battery, Joystick, PadFacts, PadInfo, Result, SdlVersion};

#[derive(Default)]
pub struct WindowsPadFacts;

impl PadFacts for WindowsPadFacts {
    fn battery_of(&self, _pad: &PadInfo) -> Option<Battery> {
        None
    }

    fn address_of(&self, _pad: &PadInfo) -> Option<String> {
        None
    }

    fn is_ignored(&self, _pad: &PadInfo) -> bool {
        false
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[
            // SDL2 would read an Xbox pad through RawInput and SDL3 through XInput: two GUIDs and two orders
            // of buttons for one pad.
            ("SDL_JOYSTICK_RAWINPUT", "0"),
            // An Xbox pad that comes back can reach this driver before XInput: one pad, two joysticks, and
            // the ghost is player 1. spec 06 R25
            ("SDL_JOYSTICK_WGI", "0"),
        ]
    }

    fn reader_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1"),
            ("SDL_NO_SIGNAL_HANDLERS", "1"),
            // Rumble switches a Bluetooth DualShock 4 to reports the interface's Gamepad API misreads.
            ("SDL_JOYSTICK_HIDAPI_PS4_RUMBLE", "0"),
            ("SDL_JOYSTICK_HIDAPI_PS5_RUMBLE", "0"),
        ]
    }

    /// Beside the program, by its full path: never a DLL of the same name from somewhere else.
    fn sdl_library(&self, version: SdlVersion) -> PathBuf {
        let name = match version {
            SdlVersion::Sdl2 => "SDL2.dll",
            SdlVersion::Sdl3 => "SDL3.dll",
        };
        std::env::current_exe().map(|program| program.with_file_name(name)).unwrap_or_else(|_| name.into())
    }

    fn refused_devices(&self) -> Option<(usize, usize)> {
        None
    }

    fn joysticks(&self, limit: Duration) -> Result<Vec<Joystick>> {
        joysticks::ask(limit)
    }
}
