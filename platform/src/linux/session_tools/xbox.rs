//! What an Xbox 360 pad says for each event of another pad. Every number is of the kernel's
//! `input-event-codes.h`.

use std::{collections::BTreeMap, ops::RangeInclusive};

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const BTN_SOUTH: u16 = 0x130;

const SYN_REPORT: u16 = 0;
pub const STICKS: [u16; 4] = [0, 1, 3, 4];
pub const TRIGGERS: [u16; 2] = [2, 5];
pub const HATS: [u16; 2] = [0x10, 0x11];
pub const STICK: RangeInclusive<i32> = -32768..=32767;
pub const TRIGGER: RangeInclusive<i32> = 0..=255;

/// (of the pad, of the Xbox pad). The driver `xpad` calls X 0x133 and Y 0x134, the other way round of the
/// kernel's names: without the exchange, square is Y.
const BUTTONS: [(u16, u16); 10] = [
    (BTN_SOUTH, BTN_SOUTH),
    (0x131, 0x131),
    (0x134, 0x133),
    (0x133, 0x134),
    (0x136, 0x136),
    (0x137, 0x137),
    (0x13a, 0x13a),
    (0x13b, 0x13b),
    (0x13d, 0x13d),
    (0x13e, 0x13e),
];
/// Declared, or SDL gives the buttons other numbers than those of a real one. Never sent: the real pad already
/// brings PS to GameCore, and a copy would be a second press.
const GUIDE: u16 = 0x13c;
/// Buttons of a cross: the axis they are, and which way.
const CROSS: [(u16, u16, i32); 4] =
    [(0x220, 0x11, -1), (0x221, 0x11, 1), (0x222, 0x10, -1), (0x223, 0x10, 1)];
/// Triggers that only click.
const CLICKS: [(u16, u16); 2] = [(0x138, 2), (0x139, 5)];

/// Kind, code, value.
pub type Event = (u16, u16, i32);
/// What each axis of a pad can say.
pub type Ranges = BTreeMap<u16, RangeInclusive<i32>>;

pub fn buttons() -> impl Iterator<Item = u16> {
    BUTTONS.iter().map(|(_, button)| *button).chain([GUIDE])
}

/// Nothing held, everything in the middle.
pub fn at_rest() -> Vec<Event> {
    let axes = STICKS.into_iter().chain(TRIGGERS).chain(HATS).map(|axis| (EV_ABS, axis, 0));
    buttons().map(|button| (EV_KEY, button, 0)).chain(axes).chain([(EV_SYN, SYN_REPORT, 0)]).collect()
}

/// `None`: an Xbox pad has nothing for it.
pub fn translate((kind, code, value): Event, ranges: &Ranges) -> Option<Event> {
    match kind {
        EV_SYN => (code == SYN_REPORT).then_some((EV_SYN, SYN_REPORT, 0)),
        EV_KEY => {
            if let Some((_, button)) = BUTTONS.iter().find(|(from, _)| *from == code) {
                return Some((EV_KEY, *button, value));
            }
            if let Some((_, axis, way)) = CROSS.iter().find(|(from, ..)| *from == code) {
                return Some((EV_ABS, *axis, if value == 0 { 0 } else { *way }));
            }
            let (_, axis) = CLICKS.iter().find(|(from, axis)| *from == code && !ranges.contains_key(axis))?;
            Some((EV_ABS, *axis, if value == 0 { 0 } else { *TRIGGER.end() }))
        }
        EV_ABS => {
            let range = ranges.get(&code)?;
            let value = match code {
                _ if STICKS.contains(&code) => scale(value, range, &STICK),
                _ if TRIGGERS.contains(&code) => scale(value, range, &TRIGGER),
                _ if HATS.contains(&code) => value.clamp(-1, 1),
                _ => return None,
            };
            Some((EV_ABS, code, value))
        }
        _ => None,
    }
}

fn scale(value: i32, from: &RangeInclusive<i32>, to: &RangeInclusive<i32>) -> i32 {
    let [low, high, to_low, to_high] = [*from.start(), *from.end(), *to.start(), *to.end()].map(i64::from);
    if high <= low {
        return *to.start();
    }
    let value = i64::from(value).clamp(low, high);
    i32::try_from(to_low + (value - low) * (to_high - to_low) / (high - low)).unwrap_or(*to.start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dualshock_speaks_like_an_xbox_pad() {
        let ranges: Ranges = [(0, 0..=255), (2, 0..=255), (0x10, -1..=1)].into();
        let said = |event| translate(event, &ranges);
        assert_eq!(said((EV_KEY, 0x134, 1)), Some((EV_KEY, 0x133, 1)), "square is X");
        assert_eq!(said((EV_KEY, 0x133, 1)), Some((EV_KEY, 0x134, 1)), "triangle is Y");
        assert_eq!(said((EV_KEY, GUIDE, 1)), None, "PS is GameCore's");
        assert_eq!(said((EV_ABS, 0, 0)), Some((EV_ABS, 0, -32768)));
        assert_eq!(said((EV_ABS, 0, 255)), Some((EV_ABS, 0, 32767)));
        assert_eq!(said((EV_ABS, 0x10, -1)), Some((EV_ABS, 0x10, -1)));
        assert_eq!(said((EV_KEY, 0x138, 1)), None, "the axis of the trigger says it already");
        assert_eq!(said((EV_KEY, 0x139, 1)), Some((EV_ABS, 5, 255)), "a trigger that only clicks");
        assert_eq!(said((EV_KEY, 0x220, 1)), Some((EV_ABS, 0x11, -1)));
        assert_eq!(said((EV_KEY, 0x220, 0)), Some((EV_ABS, 0x11, 0)));
        assert_eq!(said((EV_SYN, 0, 0)), Some((EV_SYN, 0, 0)));
        assert_eq!(said((4, 4, 1)), None);
    }
}
