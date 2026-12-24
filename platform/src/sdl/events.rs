//! SDL2's events, read from their bytes. The offsets are those of `SDL_events.h`, the same on every system.

use super::library::EventBytes;
use crate::{PadAxis, PadButton};

/// `SDL_CONTROLLER_BUTTON_GUIDE`.
pub const GUIDE: u8 = 5;

/// `which` is SDL's instance number of the joystick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdlEvent {
    Added,
    Removed { which: i32 },
    JoyButton { which: i32, index: u8, is_down: bool },
    JoyAxis { which: i32, index: u8, value: i16 },
    JoyHat { which: i32, index: u8, value: u8 },
    PadButton { which: i32, index: u8, is_down: bool },
    PadAxis { which: i32, index: u8, value: i16 },
}

/// `None`: an event GameCore has no use for.
pub fn read(bytes: &EventBytes) -> Option<SdlEvent> {
    let [kind_and_time, which_and_part, value, ..] = bytes.map(u64::to_ne_bytes);
    let [k0, k1, k2, k3, ..] = kind_and_time;
    let [w0, w1, w2, w3, index, small, ..] = which_and_part;
    let [v0, v1, ..] = value;
    let which = i32::from_ne_bytes([w0, w1, w2, w3]);
    let value = i16::from_ne_bytes([v0, v1]);
    Some(match u32::from_ne_bytes([k0, k1, k2, k3]) {
        0x600 => SdlEvent::JoyAxis { which, index, value },
        0x602 => SdlEvent::JoyHat { which, index, value: small },
        0x603 => SdlEvent::JoyButton { which, index, is_down: true },
        0x604 => SdlEvent::JoyButton { which, index, is_down: false },
        // Its number is a place in a list that may have changed since: the list is read again instead.
        0x605 => SdlEvent::Added,
        0x606 => SdlEvent::Removed { which },
        0x650 => SdlEvent::PadAxis { which, index, value },
        0x651 => SdlEvent::PadButton { which, index, is_down: true },
        0x652 => SdlEvent::PadButton { which, index, is_down: false },
        _ => return None,
    })
}

/// `SDL_GameControllerButton`. `None`: paddles, touchpad and the like, which nobody listens to.
pub fn button(index: u8) -> Option<PadButton> {
    use PadButton::{Down, East, Guide, L1, L3, Left, North, R1, R3, Right, Select, South, Start, Up, West};
    let order = [South, East, West, North, Select, Guide, Start, L3, R3, L1, R1, Up, Down, Left, Right];
    order.get(usize::from(index)).copied()
}

/// `SDL_GameControllerAxis`.
pub fn axis(index: u8) -> Option<PadAxis> {
    use PadAxis::{L2, LeftX, LeftY, R2, RightX, RightY};
    [LeftX, LeftY, RightX, RightY, L2, R2].get(usize::from(index)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(kind: u32, which: i32, part: [u8; 8]) -> EventBytes {
        let [w0, w1, w2, w3] = which.to_ne_bytes();
        let [index, small, _, _, v0, v1, ..] = part;
        let mut event = EventBytes::default();
        event[0] = u64::from_ne_bytes([kind.to_ne_bytes(), [9; 4]].concat().try_into().unwrap());
        event[1] = u64::from_ne_bytes([w0, w1, w2, w3, index, small, 7, 7]);
        event[2] = u64::from_ne_bytes([v0, v1, 0, 0, 0, 0, 0, 0]);
        event
    }

    #[test]
    fn events_are_read_where_sdl_writes_them() {
        let [low, high] = (-20_000_i16).to_ne_bytes();
        assert_eq!(
            read(&bytes(0x600, 3, [4, 0, 0, 0, low, high, 0, 0])),
            Some(SdlEvent::JoyAxis { which: 3, index: 4, value: -20_000 })
        );
        assert_eq!(
            read(&bytes(0x602, 3, [1, 8, 0, 0, 0, 0, 0, 0])),
            Some(SdlEvent::JoyHat { which: 3, index: 1, value: 8 })
        );
        assert_eq!(
            read(&bytes(0x652, 70_000, [5, 0, 0, 0, 0, 0, 0, 0])),
            Some(SdlEvent::PadButton { which: 70_000, index: GUIDE, is_down: false })
        );
        assert_eq!(read(&bytes(0x606, 2, [0; 8])), Some(SdlEvent::Removed { which: 2 }));
        assert_eq!(read(&bytes(0x100, 2, [0; 8])), None);
    }

    #[test]
    fn names_follow_sdl_s_order() {
        assert_eq!(button(GUIDE), Some(PadButton::Guide));
        assert_eq!(button(14), Some(PadButton::Right));
        assert_eq!(button(15), None);
        assert_eq!(axis(4), Some(PadAxis::L2));
        assert_eq!(axis(6), None);
    }
}
