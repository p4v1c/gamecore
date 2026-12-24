//! Linux: pads. Not written yet: every answer is "unavailable".

use crate::{Battery, PadFacts, PadInfo};

#[derive(Default)]
pub struct LinuxPadFacts;

impl PadFacts for LinuxPadFacts {
    fn battery_of(&self, _pad: &PadInfo) -> Option<Battery> {
        None
    }

    fn is_ignored(&self, _pad: &PadInfo) -> bool {
        false
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
}
