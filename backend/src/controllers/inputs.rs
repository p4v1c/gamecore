//! Which button of a pad is "A", as an SDL numbers them. For emulators that keep raw numbers.
//! Spec 06 §1.14.
//!
//! The GUID and the numbers always come from one answer: another library, or another driver of the same one,
//! numbers the same pad otherwise.

use std::{collections::BTreeMap, path::Path, time::Duration};

use platform::{Os, PadInfo, SdlPad, SdlQuestion, SdlVersion, files};

use super::{
    ConnectedPad,
    mapping_line::{MappingLine, is_plain_driver, model_of, platform_name, without_checksum},
    sdl_answers::same_pad,
};
use crate::{App, foundation::errors::Result};

/// The names of SDL's mapping lines. Others there are no controls: `platform`, `crc`, `touchpad`.
const CONTROLS: [&str; 21] = [
    "a",
    "b",
    "x",
    "y",
    "back",
    "guide",
    "start",
    "leftstick",
    "rightstick",
    "leftshoulder",
    "rightshoulder",
    "lefttrigger",
    "righttrigger",
    "dpup",
    "dpdown",
    "dpleft",
    "dpright",
    "leftx",
    "lefty",
    "rightx",
    "righty",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Button(u8),
    /// `is_negative`: the control is pushed towards the low end.
    Axis {
        index: u8,
        is_negative: bool,
    },
    Hat {
        index: u8,
        direction: Direction,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Right,
    Down,
    Left,
}

impl Input {
    /// `b3`, `a2`, `+a2`, `-a2`, `a1~`, `h0.4`. `None`: anything else, a diagonal of a hat too.
    pub fn read(token: &str) -> Option<Self> {
        let token = token.trim();
        let (sign, bare) = match token.strip_prefix(['+', '-']) {
            Some(bare) => (token.get(..1), bare),
            None => (None, token),
        };
        if let Some(button) = bare.strip_prefix('b') {
            return button.parse().ok().map(Self::Button);
        }
        if let Some(axis) = bare.strip_prefix('a') {
            // An axis that goes the other way round: pushed right, or pressed, it goes down.
            let (index, is_inverted) = match axis.strip_suffix('~') {
                Some(index) => (index, true),
                None => (axis, false),
            };
            let is_negative = (sign == Some("-")) != is_inverted;
            return index.parse().ok().map(|index| Self::Axis { index, is_negative });
        }
        let (index, mask) = bare.strip_prefix('h')?.split_once('.')?;
        let direction = match mask {
            "1" => Direction::Up,
            "2" => Direction::Right,
            "4" => Direction::Down,
            "8" => Direction::Left,
            _ => return None,
        };
        index.parse().ok().map(|index| Self::Hat { index, direction })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    /// Pressed one by one by the owner, in the mapping wizard.
    Owner,
    Sdl,
}

/// One pad as one SDL reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadInputs {
    pub guid: String,
    pub source: InputSource,
    controls: BTreeMap<String, Input>,
}

#[cfg_attr(not(test), allow(dead_code, reason = "until the first pack that keeps raw numbers"))]
impl PadInputs {
    /// By the names of SDL: `a`, `dpup`, `leftx`.
    pub fn get(&self, control: &str) -> Option<Input> {
        self.controls.get(control).copied()
    }

    /// Only when the control really is a button: the number of a hat in its place is a file the emulator
    /// takes without a word, and a cross that does nothing.
    pub fn button(&self, control: &str) -> Option<u8> {
        match self.get(control)? {
            Input::Button(index) => Some(index),
            _ => None,
        }
    }

    fn read(guid: &str, source: InputSource, line: &MappingLine) -> Option<Self> {
        let controls: BTreeMap<String, Input> = line
            .fields()
            .filter(|(name, _)| CONTROLS.contains(name))
            .filter_map(|(name, token)| Some((name.to_owned(), Input::read(token)?)))
            .collect();
        (!controls.is_empty()).then(|| Self { guid: guid.to_owned(), source, controls })
    }
}

/// The inputs of this pad for the emulator that loads `library`; `None`: GameCore's own SDL2. Blocks: up to
/// three questions of `limit` each.
///
/// The owner's capture comes first where that SDL reads the pad as the wizard did, then what SDL knows by
/// itself. `Ok(None)`: neither, and nothing may be written: a file full of guesses looks right and is not.
///
/// # Errors
/// SDL could not be asked. That passes: try again. An emulator whose own library is not found must be
/// refused by the caller, and never answered for by another library.
pub fn inputs_of(
    app: &App,
    pad: &ConnectedPad,
    library: Option<&Path>,
    limit: Duration,
) -> Result<Option<PadInputs>> {
    let seen = ask(app, pad, library, None, limit)?;
    seen.map_or(Ok(None), |seen| inputs_seen(app, pad, library, limit, &seen))
}

fn ask(
    app: &App,
    pad: &ConnectedPad,
    library: Option<&Path>,
    hidapi: Option<bool>,
    limit: Duration,
) -> Result<Option<SdlPad>> {
    let library = library.map(Path::to_owned);
    let question = SdlQuestion { version: SdlVersion::Sdl2, library, mappings: None, hidapi, limit };
    Ok(same_pad(&app.machine.pad_reader.ask_sdl(&question)?, &pad.device))
}

/// `inputs_of`, when that SDL has said already how it sees the pad.
pub fn inputs_seen(
    app: &App,
    pad: &ConnectedPad,
    library: Option<&Path>,
    limit: Duration,
    seen: &SdlPad,
) -> Result<Option<PadInputs>> {
    let guid = without_checksum(&seen.guid);
    let captures = app.controllers.mappings.captures()?;
    let capture = captures.iter().find_map(|capture| {
        MappingLine::read(&capture.line).filter(|line| line.guid.eq_ignore_ascii_case(&guid))
    });
    if let Some(line) = capture {
        // The two GUIDs differ when SDL has a driver of its own for this pad, with another order of buttons.
        let ask = |hidapi| ask(app, pad, library, Some(hidapi), limit);
        let (with, without) = (ask(true)?, ask(false)?);
        let is_same = matches!((&with, &without), (Some(with), Some(without)) if with.guid == without.guid);
        if is_same {
            return Ok(PadInputs::read(&seen.guid, InputSource::Owner, &line));
        }
        log::info!(
            "{}: the owner's mapping is not used, SDL reads this pad by a driver of its own",
            pad.label
        );
    }
    Ok(MappingLine::read(&seen.mapping).and_then(|line| PadInputs::read(&seen.guid, InputSource::Sdl, &line)))
}

/// The inputs of this pad as Windows' plain driver numbers them, for an emulator that reads its pads without
/// any SDL. `None`: nobody has written them down. Blocks.
pub fn plain_inputs_of(app: &App, pad: &PadInfo) -> Result<Option<PadInputs>> {
    /// What Windows' Xbox driver shows to a program that does not use XInput, whoever made the pad.
    const XBOX_PAD: (u16, u16) = (0x045e, 0x02ff);
    let is_xbox = pad.xinput_slot.is_some() || pad.path.starts_with("XInput#");
    let (vendor, product) = if is_xbox { XBOX_PAD } else { (pad.vendor, pad.product) };
    let model = Some((format!("{vendor:04x}"), format!("{product:04x}")));
    let Some(file) = app.controllers.mappings.served_file() else { return Ok(None) };
    let known = String::from_utf8_lossy(&files::read_shared(&file)?).into_owned();
    // The lines of SDL's own drivers number the buttons otherwise.
    let is_ours = |line: &MappingLine| {
        model_of(line.guid) == model
            && is_plain_driver(line.guid)
            && line.token("platform") == Some(platform_name(Os::Windows))
    };
    // The last one, as in SDL: the owner's own come after the shipped ones.
    let line = known.lines().filter_map(MappingLine::read).rfind(is_ours);
    Ok(line.and_then(|line| PadInputs::read(line.guid, InputSource::Sdl, &line)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::server::testing::TestServer;

    #[test]
    fn every_token_of_the_shipped_file_is_understood() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/data/gamecontrollerdb.txt");
        let text = std::fs::read_to_string(file).unwrap();
        let mut inverted = 0;
        for line in text.lines().filter_map(MappingLine::read) {
            for (name, token) in line.fields().filter(|(name, _)| CONTROLS.contains(name)) {
                inverted += usize::from(token.ends_with('~'));
                assert!(
                    Input::read(token).is_some() || token.starts_with('h'),
                    "{}: {name}:{token}",
                    line.name
                );
            }
        }
        assert!(inverted > 0);
    }

    #[test]
    fn tokens() {
        let axis = |index, is_negative| Some(Input::Axis { index, is_negative });
        assert_eq!(Input::read("b12"), Some(Input::Button(12)));
        assert_eq!(
            (Input::read("a2"), Input::read("+a2"), Input::read("-a2")),
            (axis(2, false), axis(2, false), axis(2, true))
        );
        assert_eq!((Input::read("a1~"), Input::read("-a1~")), (axis(1, true), axis(1, false)));
        assert_eq!(Input::read("h1.8"), Some(Input::Hat { index: 1, direction: Direction::Left }));
        for bad in ["", "h0.3", "h0", "b", "a", "k4", "b999"] {
            assert_eq!(Input::read(bad), None, "{bad}");
        }
    }

    fn connected(server: &TestServer, number: usize) -> ConnectedPad {
        let device = server.app.machine.pad_reader.pads().remove(number);
        ConnectedPad::new(device)
    }

    fn capture(server: &TestServer, guid: &str) {
        let line = format!("{guid},Mine,a:b4,dpup:h0.1,platform:Linux,");
        server.app.controllers.mappings.save(&[line]).unwrap();
    }

    const ASK: Duration = Duration::from_secs(1);

    // spec 06 R59, R65
    #[test]
    fn the_owner_s_capture_is_used_until_it_is_forgotten() {
        let server = TestServer::start();
        let pad = connected(&server, 1);
        assert_eq!(inputs_of(&server.app, &pad, None, ASK).unwrap(), None, "nobody knows it");
        capture(&server, &pad.device.guid);
        let inputs = inputs_of(&server.app, &pad, None, ASK).unwrap().unwrap();
        assert_eq!((inputs.source, inputs.button("a")), (InputSource::Owner, Some(4)));
        assert_eq!(inputs.button("dpup"), None, "a hat is no button");
        assert_eq!(inputs.get("dpup"), Some(Input::Hat { index: 0, direction: Direction::Up }));
        server.app.controllers.mappings.forget(&pad.device.guid).unwrap();
        assert_eq!(inputs_of(&server.app, &pad, None, ASK).unwrap(), None);
    }

    // spec 06 R59
    #[test]
    fn a_capture_is_refused_where_sdl_has_a_driver_of_its_own() {
        let server = TestServer::start();
        let pad = connected(&server, 0);
        // The fake SDL2 reads a Sony pad by its own driver, but for a question without it.
        capture(&server, "050000004c050000e60c000000816800");
        assert_eq!(inputs_of(&server.app, &pad, None, ASK).unwrap(), None);
    }

    // spec 06 R56, R59
    #[test]
    fn the_guid_and_the_numbers_come_from_one_answer() {
        let server = TestServer::start();
        let pad = connected(&server, 1);
        let guid = "030096cc0df000000100000001000000";
        let known = json!({"version": "sdl2", "pads": [{"vendor": 0xf00d, "product": 1, "guid": guid, "name": "",
            "path": "", "address": null, "axes": 2, "mapping": format!("{guid},*,a:b1,leftx:a0,crc:cc96,")}]});
        server.pc().happen("sdl-answers", &known).unwrap();
        let inputs = inputs_of(&server.app, &pad, None, ASK).unwrap().unwrap();
        assert_eq!((inputs.guid.as_str(), inputs.source), (guid, InputSource::Sdl));
        assert_eq!((inputs.button("a"), inputs.get("crc")), (Some(1), None));
        server.pc().refuse("sdl", true);
        assert!(inputs_of(&server.app, &pad, None, ASK).is_err(), "not the same as an unknown pad");
    }
}
