//! The connected pads as the controller page draws them. Spec 06 §1.7.

use platform::{Bus, SdlVersion};
use serde::Serialize;

use super::{
    ConnectedPad,
    mapping_line::{MappingLine, without_checksum},
    names::{self, NameSource},
};
use crate::App;

/// The field of SDL, and the control of the drawing.
const DRAWN: [(&str, &str); 17] = [
    ("a", "south"),
    ("b", "east"),
    ("x", "west"),
    ("y", "north"),
    ("back", "select"),
    ("start", "start"),
    ("guide", "home"),
    ("leftshoulder", "l1"),
    ("rightshoulder", "r1"),
    ("lefttrigger", "l2"),
    ("righttrigger", "r2"),
    ("dpup", "up"),
    ("dpdown", "down"),
    ("dpleft", "left"),
    ("dpright", "right"),
    ("leftx", "ls"),
    ("rightx", "rs"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PadRow {
    pub id: String,
    pub player: Option<u8>,
    pub name: String,
    pub kernel_name: String,
    pub vendor: String,
    pub product: String,
    pub connection: &'static str,
    pub battery: Option<u8>,
    pub charging: bool,
    /// `mapped` by the owner, `sdl` or `table`: an emulator that goes by names finds it; `unknown`.
    pub known: &'static str,
    /// `None`: nobody says what this pad has.
    pub controls: Option<Vec<&'static str>>,
    pub analog_triggers: bool,
}

/// Every connected pad, players first. Blocks: SDL is asked.
pub fn rows(app: &App) -> Vec<PadRow> {
    let batteries = super::batteries(app);
    let row = |pad: ConnectedPad| {
        let name = names::resolve(app, &pad.device);
        let layout = layout_of(app, &pad);
        let battery = batteries.iter().find(|battery| battery.name == pad.device.device.0);
        PadRow {
            id: pad.key.clone(),
            player: pad.player,
            name: names::for_a_person(app, &pad.device, &name),
            vendor: names::hex(pad.device.vendor),
            product: names::hex(pad.device.product),
            connection: match pad.device.bus {
                Bus::Usb => "USB",
                Bus::Bluetooth => "Bluetooth",
                Bus::Other => "Wired",
            },
            battery: battery.map(|battery| battery.level),
            charging: battery.is_some_and(|battery| battery.charging),
            known: match (layout.is_owners, name.source) {
                (true, _) => "mapped",
                (false, NameSource::Sdl3) => "sdl",
                (false, NameSource::Table) => "table",
                (false, NameSource::Unknown) => "unknown",
            },
            controls: layout.controls,
            analog_triggers: layout.has_analog_triggers,
            kernel_name: pad.device.name,
        }
    };
    super::pads(app).into_iter().map(row).collect()
}

struct Layout {
    controls: Option<Vec<&'static str>>,
    has_analog_triggers: bool,
    is_owners: bool,
}

/// From the owner's capture when SDL is really told it, else from what SDL knows.
fn layout_of(app: &App, pad: &ConnectedPad) -> Layout {
    let unknown = Layout { controls: None, has_analog_triggers: true, is_owners: false };
    let seen = match app.controllers.sdl.find(app, SdlVersion::Sdl2, &pad.device) {
        Ok(Some(seen)) => seen,
        Ok(None) => return unknown,
        Err(error) => {
            log::warn!("SDL2 does not describe {}: {}", pad.label, error.words());
            return unknown;
        }
    };
    let guid = without_checksum(&seen.guid);
    let captures = app.controllers.mappings.captures().unwrap_or_else(|error| {
        log::warn!("the owner's mappings are not read: {}", error.words());
        Vec::new()
    });
    let served = captures.iter().filter(|capture| capture.is_served);
    let mut lines = served.filter_map(|capture| MappingLine::read(&capture.line));
    if let Some(line) = lines.find(|line| line.guid.eq_ignore_ascii_case(&guid)) {
        return Layout { is_owners: true, ..read_layout(&line) };
    }
    MappingLine::read(&seen.mapping).map_or(unknown, |line| read_layout(&line))
}

fn read_layout(line: &MappingLine) -> Layout {
    let has = |field: &str| line.token(field).is_some_and(|token| !token.is_empty());
    let drawn = DRAWN.iter().filter(|(field, _)| has(field));
    let mut controls: Vec<&str> = drawn.map(|(_, control)| *control).collect();
    controls.sort_unstable();
    // A trigger that is a button is all or nothing, and is drawn as one.
    let is_analog = |field: &str| {
        line.token(field).is_some_and(|token| token.trim_start_matches(['+', '-']).starts_with('a'))
    };
    Layout {
        controls: Some(controls),
        has_analog_triggers: is_analog("lefttrigger") || is_analog("righttrigger"),
        is_owners: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_is_drawn_from_its_mapping() {
        let read = |bindings: &str| {
            let line = format!("030000000df000000100000000000000,Pad,{bindings}");
            read_layout(&MappingLine::read(&line).unwrap())
        };
        let layout = read("y:b3,a:b0,lefttrigger:+a5,leftx:a0,leftstick:b9,platform:Linux,");
        assert_eq!(layout.controls.unwrap(), ["l2", "ls", "north", "south"]);
        assert!(layout.has_analog_triggers);
        assert!(!read("lefttrigger:b6,righttrigger:b7,").has_analog_triggers);
    }
}
