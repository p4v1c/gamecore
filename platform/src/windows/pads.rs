//! Windows: pads. Not written yet: every answer is "unavailable".

use crate::{Battery, PadFacts, PadInfo};

#[derive(Default)]
pub struct WindowsPadFacts;

impl PadFacts for WindowsPadFacts {
    fn battery_of(&self, _pad: &PadInfo) -> Option<Battery> {
        None
    }

    fn is_ignored(&self, _pad: &PadInfo) -> bool {
        false
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[("SDL_JOYSTICK_RAWINPUT", "0"), ("SDL_JOYSTICK_WGI", "0"), ("SDL_JOYSTICK_HIDAPI_PS4_RUMBLE", "0")]
    }
}
