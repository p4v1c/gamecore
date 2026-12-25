//! The pads of melonDS: raw numbers of its own SDL2. Player 1 is set up as he connects; the others have an
//! instance of melonDS each, written just before a game they share.

pub mod instances;

use crate::{
    controllers::inputs::{Direction, Input, PadInputs},
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Launch, Pad, PadCode, Settings},
    },
};

const JOYSTICK: &str = "Instance0.Joystick";

/// melonDS's key, and SDL's name. The DS's A, B, X and Y are the buttons of the same name.
const KEYS: [(&str, &str); 12] = [
    ("A", "a"),
    ("B", "b"),
    ("X", "x"),
    ("Y", "y"),
    ("L", "leftshoulder"),
    ("R", "rightshoulder"),
    ("Start", "start"),
    ("Select", "back"),
    ("Up", "dpup"),
    ("Down", "dpdown"),
    ("Left", "dpleft"),
    ("Right", "dpright"),
];

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let values = values(pad.inputs()?, pad.pad.device.counts.hats > 0);
        if values.is_empty() {
            return Ok(Answer::Skipped(format!("nobody knows the buttons of {}", pad.pad.label)));
        }
        let target = settings.target()?;
        settings.change(&target, |text| {
            let body = ini::body(text, JOYSTICK).map(|body| with_values(body, &values));
            Ok(body.map_or_else(|| text.to_owned(), |body| ini::set_body(text, JOYSTICK, &body)))
        })?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, _pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        let Some(body) = ini::body(block, JOYSTICK) else { return Ok(None) };
        let target = settings.target()?;
        settings.change(&target, |text| Ok(ini::set_body(text, JOYSTICK, &without_l3(body))))?;
        Ok(Some(Answer::Done))
    }

    fn renumber(&self, settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
        instances::write(settings, launch)
    }
}

/// melonDS's numbers for a pad: a button by its own, a hat as `0x100`, its rank and its direction. A key that
/// is an axis has none, and keeps what it had. Of a pad nobody knows, the cross at least, when it is a hat.
fn values(inputs: Option<&PadInputs>, has_hat: bool) -> Vec<(&'static str, u16)> {
    let number = |input| match input {
        Input::Button(index) => Some(u16::from(index)),
        Input::Hat { index, direction } => {
            let direction = match direction {
                Direction::Up => 1,
                Direction::Right => 2,
                Direction::Down => 4,
                Direction::Left => 8,
            };
            Some(0x100 | u16::from(index) << 4 | direction)
        }
        Input::Axis { .. } => None,
    };
    let known = |inputs: &PadInputs| {
        KEYS.iter().filter_map(|(key, control)| Some((*key, number(inputs.get(control)?)?))).collect()
    };
    let values: Vec<_> = inputs.map(known).unwrap_or_default();
    if values.is_empty() && has_hat {
        return vec![("Up", 0x101), ("Right", 0x102), ("Down", 0x104), ("Left", 0x108)];
    }
    values
}

/// Only the keys melonDS has written already: it writes them all.
fn with_values(body: &str, values: &[(&str, u16)]) -> String {
    let new = |line: &str| {
        let (key, old) = line.split_once('=')?;
        old.trim().parse::<i64>().ok()?;
        let (key, value) = values.iter().find(|(known, _)| *known == key.trim())?;
        let end = line.get(line.trim_end().len()..).unwrap_or_default();
        Some(format!("{key} = {value}{end}"))
    };
    body.split_inclusive('\n').map(|line| new(line).unwrap_or_else(|| line.to_owned())).collect()
}

/// An old mapping may have L3 swap the screens, which GameCore does now with the same button.
fn without_l3(body: &str) -> String {
    let is_swap =
        |line: &str| line.split_once('=').is_some_and(|(key, _)| key.trim() == "HK_SwapScreenEmphasis");
    let lines = body.split_inclusive('\n');
    lines.map(|line| if is_swap(line) { "HK_SwapScreenEmphasis = -1\n" } else { line }).collect()
}

#[cfg(test)]
mod tests {
    use platform::Os;

    use super::*;
    use crate::{
        foundation::worker::Deadline,
        packs::pads::{
            PadOutcome, restore,
            scenarios::{DS4, LONG, Played, replay},
        },
    };

    #[test]
    fn the_recorded_scenarios() {
        replay("melonds");
    }

    #[test]
    fn a_pad_nobody_knows_has_its_cross_when_it_is_a_hat() {
        assert_eq!(values(None, true)[0], ("Up", 257));
        assert_eq!(values(None, false), []);
        assert_eq!(
            with_values("Up = -1\nHK_Up = 3\nUp = \"x\"\n", &[("Up", 257)]),
            "Up = 257\nHK_Up = 3\nUp = \"x\"\n"
        );
    }

    #[test]
    fn a_mapping_made_by_hand_is_given_back_without_its_l3() {
        let pc = Played::on("melonds", Os::Linux);
        let until = Deadline::after(LONG);
        let block = "[Instance0.Joystick]\nA = 42\nHK_SwapScreenEmphasis = 7\n";
        let done = restore(&pc.server.app, &pc.pack, 1, &pc.pad(1, &DS4, 0), block, &until).unwrap();
        assert!(matches!(done, Some(PadOutcome::Written(_))));
        let text = pc.text("melonDS.toml");
        assert_eq!(ini::value(&text, JOYSTICK, "A"), Some("42"));
        assert_eq!(ini::value(&text, JOYSTICK, "HK_SwapScreenEmphasis"), Some("-1"));
        assert_eq!(ini::value(&text, "Instance0.Keyboard", "HK_SwapScreenEmphasis"), Some("16777275"));
    }
}
