//! mGBA: `[gba.input.SDLB]` of `config.ini` keeps raw numbers of its own SDL2, and the pad's GUID with them.
//! `gb` and `gbc` play with this file.

use regex::Regex;

use crate::{
    controllers::inputs::{Input, PadInputs},
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Pad, PadCode, Settings},
    },
};

const SECTION: &str = "gba.input.SDLB";
/// The keys of this section that are the pad's. Its other lines are the owner's tilt and gyro settings.
const OWNED: &str = r"^(device0|key[A-Za-z]+|hat\d+(Up|Down|Left|Right)|axis[A-Za-z]+(Axis|Value))=";
/// The button in mGBA's key, SDL's name of it, and its number on a GBA, which a hat gives.
const BUTTONS: [(&str, &str, u8); 10] = [
    ("A", "a", 0),
    ("B", "b", 1),
    ("Select", "back", 2),
    ("Start", "start", 3),
    ("Right", "dpright", 4),
    ("Left", "dpleft", 5),
    ("Up", "dpup", 6),
    ("Down", "dpdown", 7),
    ("R", "rightshoulder", 8),
    ("L", "leftshoulder", 9),
];
const STICK: [(&str, &str, char, i32); 4] = [
    ("Left", "leftx", '-', -12288),
    ("Right", "leftx", '+', 12288),
    ("Up", "lefty", '-', -12288),
    ("Down", "lefty", '+', 12288),
];

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let Some(lines) = pad.inputs()?.and_then(lines_of) else {
            return Ok(Answer::Skipped(format!("the buttons of {} are not known", pad.pad.label)));
        };
        let owned = Regex::new(OWNED)?;
        settings.change(&settings.target()?, |text| {
            let kept = ini::body(text, SECTION).unwrap_or_default().split_inclusive('\n');
            let kept: String = kept.filter(|line| !owned.is_match(line.trim())).collect();
            Ok(ini::set_body(text, SECTION, &format!("{lines}{kept}")))
        })?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, _pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        // An old version kept only the gyro of some pads: there is no button in it.
        if ini::section(block, SECTION).is_none() {
            return Ok(None);
        }
        let mut saved = block.to_owned();
        // The line that says whose it is may come before any header.
        let first = block.find('[').unwrap_or_default();
        if let Some((alone, sections)) =
            block.split_at_checked(first).filter(|(alone, _)| !alone.trim().is_empty())
        {
            let body = ini::body(sections, SECTION).unwrap_or_default().trim_end_matches('\n');
            saved = ini::set_body(sections, SECTION, &format!("{body}\n{alone}"));
        }
        settings.change(&settings.target()?, |text| {
            Ok(ini::sections(&saved).iter().fold(text.to_owned(), |text, (header, _)| {
                ini::set_body(&text, header, ini::body(&saved, header).unwrap_or_default())
            }))
        })?;
        Ok(Some(Answer::Done))
    }
}

/// `None`: nothing of this pad can be bound.
fn lines_of(inputs: &PadInputs) -> Option<String> {
    let mut lines = Vec::new();
    let mut is_bound = false;
    for (key, control, number) in BUTTONS {
        let input = inputs.get(control);
        let button = inputs.button(control);
        lines.push(format!("key{key}={}", button.map_or("-1".to_owned(), |button| button.to_string())));
        if let Some(Input::Hat { index, direction }) = input {
            lines.push(format!("hat{index}{direction:?}={number}"));
        }
        is_bound |= matches!(input, Some(Input::Button(_) | Input::Hat { .. }));
    }
    // Beside the cross, not in its place: both have always moved the player.
    for (key, control, sign, value) in STICK {
        if let Some(Input::Axis { index, .. }) = inputs.get(control) {
            lines.push(format!("axis{key}Axis={sign}{index}"));
            lines.push(format!("axis{key}Value={value}"));
            is_bound = true;
        }
    }
    lines.push(format!("device0={}", inputs.guid));
    lines.sort_by(|one, other| one.split('=').next().cmp(&other.split('=').next()));
    is_bound.then(|| lines.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::{
        foundation::worker::Deadline,
        packs::pads::{
            PadOutcome, generate, restore,
            scenarios::{DS4, LONG, Model, Played, UNKNOWN, XBOX},
        },
    };

    // As measured on the reference PC.
    const DS4_MAP: &str = "a:b0,b:b1,back:b4,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,leftshoulder:b9,\
        leftx:a0,lefty:a1,rightshoulder:b10,start:b6,";
    const XBOX_MAP: &str = "a:b0,b:b1,back:b15,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,leftshoulder:b6,\
        leftx:a0,lefty:a1,rightshoulder:b7,start:b11,";

    struct Pc(Played);

    impl Pc {
        fn on(system: Os) -> Self {
            let pc = Played::on("gba", system);
            crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
            Self(pc)
        }

        fn lists(&self, model: &Model, mapping: &str) {
            let pad = json!({"vendor": model.ids.0, "product": model.ids.1, "guid": model.guid, "name": "",
                "path": "/fake/1", "address": null, "axes": 6, "mapping": format!("{},Pad,{mapping}", model.guid)});
            self.0.server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": [pad]})).unwrap();
        }

        fn set(&self, model: &Model, mapping: &str) -> PadOutcome {
            self.lists(model, mapping);
            let (app, pad) = (&self.0.server.app, self.0.pad(1, model, 0));
            generate(app, &self.0.pack, 1, &pad, &Deadline::after(LONG)).unwrap()
        }

        fn restore(&self, block: &str) -> Option<PadOutcome> {
            let (app, pad) = (&self.0.server.app, self.0.pad(1, &XBOX, 0));
            restore(app, &self.0.pack, 1, &pad, block, &Deadline::after(LONG)).unwrap()
        }

        fn text(&self) -> String {
            self.0.text("config.ini")
        }

        fn values(&self, keys: &[&str]) -> Vec<String> {
            let text = self.text();
            keys.iter().map(|key| ini::value(&text, SECTION, key).unwrap_or("none").to_owned()).collect()
        }
    }

    const KEYS: [&str; 6] = ["keyA", "keyB", "keySelect", "keyStart", "keyL", "keyR"];

    /// Every line, for one pad.
    #[test]
    fn the_whole_section_of_a_dualshock_4() {
        let pc = Pc::on(Os::Linux);
        assert!(matches!(pc.set(&DS4, DS4_MAP), PadOutcome::Written(_)));
        let text = pc.text();
        let expected = "axisDownAxis=+1\naxisDownValue=12288\naxisLeftAxis=-0\naxisLeftValue=-12288\n\
            axisRightAxis=+0\naxisRightValue=12288\naxisUpAxis=-1\naxisUpValue=-12288\n\
            device0=03008fe54c050000cc09000000006800\nhat0Down=7\nhat0Left=5\nhat0Right=4\nhat0Up=6\n\
            keyA=0\nkeyB=1\nkeyDown=-1\nkeyL=9\nkeyLeft=-1\nkeyR=10\nkeyRight=-1\nkeySelect=4\nkeyStart=6\n\
            keyUp=-1\ntiltAxisY=3\ngyroAxisZ=-1\ngyroSensitivity=2.2e+09\ngyroAxisX=0\ntiltAxisX=2\n\
            gyroAxisY=1\n\n";
        assert_eq!(ini::body(&text, SECTION).unwrap(), expected);
        assert_eq!(pc.set(&DS4, DS4_MAP), PadOutcome::Nothing, "written once");
    }

    /// The first settings held the numbers of a DualShock 4: Y opened the map, and L1 the inventory.
    #[test]
    fn an_xbox_pad_has_its_own_numbers() {
        for system in [Os::Linux, Os::Windows] {
            let pc = Pc::on(system);
            let keyboard = |text: &str| ini::section(text, "gba.input.QT_K").unwrap().to_owned();
            let before = keyboard(&pc.text());
            pc.set(&XBOX, XBOX_MAP);
            assert_eq!(pc.values(&KEYS), ["0", "1", "15", "11", "6", "7"]);
            assert_eq!(pc.values(&["device0"]), [XBOX.guid]);
            assert_eq!(keyboard(&pc.text()), before);
        }
    }

    #[test]
    fn a_cross_of_buttons_and_one_that_is_an_axis() {
        let pc = Pc::on(Os::Linux);
        pc.set(&XBOX, "a:b0,dpup:b11,dpdown:+a7,");
        assert_eq!(pc.values(&["keyUp", "keyDown", "hat0Up", "axisUpAxis"]), ["11", "-1", "none", "none"]);
    }

    #[test]
    fn a_pad_nobody_knows_changes_nothing() {
        let pc = Pc::on(Os::Linux);
        let seed = pc.text();
        assert!(matches!(pc.set(&UNKNOWN, ""), PadOutcome::Skipped(_)));
        assert_eq!(pc.text(), seed);
    }

    #[test]
    fn a_mapping_made_by_hand_is_given_back() {
        let pc = Pc::on(Os::Linux);
        let mine = format!(
            "device0={}\n[{SECTION}]\nkeyA=3\nkeyB=2\n[gba.input-profile.x]\ntiltAxisX=2\n",
            XBOX.guid
        );
        assert!(matches!(pc.restore(&mine), Some(PadOutcome::Written(_))));
        assert_eq!(pc.values(&["keyA", "keyB", "device0", "keyL"]), ["3", "2", XBOX.guid, "none"]);
        assert_eq!(ini::value(&pc.text(), "gba.input-profile.x", "tiltAxisX"), Some("2"));
    }

    /// Those files said "restored" for ever, and the pad kept the numbers of another one.
    #[test]
    fn a_saved_mapping_without_a_button_is_of_no_use() {
        let pc = Pc::on(Os::Linux);
        assert_eq!(pc.restore("device0=x\n[gba.input-profile.x]\ntiltAxisY=3\n"), None);
    }
}
