//! The pad of Azahar: raw numbers of its own SDL2 beside the GUID, in the input profile in use. One player.

use crate::{
    controllers::inputs::{Direction, Input, PadInputs},
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Pad, PadCode, Settings},
    },
};

const SECTION: &str = "Controls";

/// Azahar's name of a button, and SDL's. `button_a` is the south one, as players set it by hand, and not the
/// one a 3DS has its A on.
const BUTTONS: [(&str, &str); 15] = [
    ("button_a", "a"),
    ("button_b", "b"),
    ("button_x", "x"),
    ("button_y", "y"),
    ("button_l", "leftshoulder"),
    ("button_r", "rightshoulder"),
    ("button_zl", "lefttrigger"),
    ("button_zr", "righttrigger"),
    ("button_start", "start"),
    ("button_select", "back"),
    ("button_home", "guide"),
    ("button_up", "dpup"),
    ("button_down", "dpdown"),
    ("button_left", "dpleft"),
    ("button_right", "dpright"),
];

/// The stick, its two axes, and the `modifier_scale` Azahar itself writes for it.
const STICKS: [(&str, &str, &str, &str); 2] =
    [("circle_pad", "leftx", "lefty", "0.680000"), ("c_stick", "rightx", "righty", "0.500000")];

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let Some(inputs) = pad.inputs()? else {
            return Ok(Answer::Skipped(format!("nobody knows the buttons of {}", pad.pad.label)));
        };
        let target = settings.target()?;
        settings.change(&target, |text| Ok(with_lines(text, &lines_for(inputs))))?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, _pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        // Saved while another input profile was in use, perhaps: its lines go in the one in use now.
        let lines: Vec<_> = block.lines().filter_map(in_a_profile).map(str::to_owned).collect();
        if lines.is_empty() {
            return Ok(None);
        }
        let target = settings.target()?;
        settings.change(&target, |text| Ok(with_lines(text, &lines)))?;
        Ok(Some(Answer::Done))
    }
}

/// `button_a=...` of `profiles\3\button_a=...`.
fn in_a_profile(line: &str) -> Option<&str> {
    let (number, rest) = line.trim().strip_prefix(r"profiles\")?.split_once('\\')?;
    number.parse::<u32>().ok().map(|_| rest)
}

/// Every line of this pad, without the name of the profile.
fn lines_for(inputs: &PadInputs) -> Vec<String> {
    let buttons = BUTTONS.iter().filter_map(|(name, control)| {
        Some((*name, binding(inputs.get(control)?, &inputs.guid, threshold(true))))
    });
    let sticks = STICKS.iter().filter_map(|(name, x, y, scale)| {
        Some((*name, stick(inputs.get(x)?, inputs.get(y)?, &inputs.guid, scale)?))
    });
    // Azahar takes a value without its `\default` for one that was never set.
    let both = |(name, value)| [format!("{name}=\"{value}\""), format!(r"{name}\default=false")];
    buttons.chain(sticks).flat_map(both).collect()
}

/// Its fields in the order of their names, as Azahar writes them.
fn binding(input: Input, guid: &str, threshold: &str) -> String {
    match input {
        Input::Button(index) => format!("button:{index},engine:sdl,guid:{guid},port:0"),
        Input::Hat { index, direction } => {
            let direction = match direction {
                Direction::Up => "up",
                Direction::Right => "right",
                Direction::Down => "down",
                Direction::Left => "left",
            };
            format!("direction:{direction},engine:sdl,guid:{guid},hat:{index},port:0")
        }
        Input::Axis { index, is_negative } => {
            let sign = if is_negative { '-' } else { '+' };
            format!("axis:{index},direction:{sign},engine:sdl,guid:{guid},port:0,threshold:{threshold}")
        }
    }
}

/// The sign goes with a half of a stick. A trigger is pressed past the same place whatever its way.
fn threshold(is_positive: bool) -> &'static str {
    if is_positive { "0.5" } else { "-0.5" }
}

/// Four halves in one value, written inside it as Azahar escapes them. `None`: no such stick.
fn stick(x: Input, y: Input, guid: &str, scale: &str) -> Option<String> {
    let half = |input, is_negative| {
        let Input::Axis { index, .. } = input else { return None };
        let whole = binding(Input::Axis { index, is_negative }, guid, threshold(!is_negative));
        Some(whole.replace(':', "$0").replace(',', "$1"))
    };
    let (up, down, left, right) = (half(y, true)?, half(y, false)?, half(x, true)?, half(x, false)?);
    Some(format!(
        "down:{down},engine:analog_from_button,left:{left},modifier_scale:{scale},right:{right},up:{up}"
    ))
}

/// Puts the lines in the profile in use, sorted as Qt sorts them. What they do not name stays there: its name,
/// the touch screen, the motion.
fn with_lines(text: &str, lines: &[String]) -> String {
    // Qt counts from 0 in `profile`, and from 1 in the names.
    let used = ini::value(text, SECTION, "profile").and_then(|number| number.parse::<u32>().ok());
    let prefix = format!(r"profiles\{}\", used.unwrap_or(0).saturating_add(1));
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let name = |line: &str| line.split_once('=').map(|(name, _)| name.trim().to_owned());

    let mut profile: Vec<String> = lines.iter().map(|line| format!("{prefix}{line}{end}")).collect();
    let new: Vec<_> = profile.iter().filter_map(|line| name(line)).collect();
    let mut before = String::new();
    let mut after = String::new();
    let mut is_past = false;
    for line in ini::body(text, SECTION).unwrap_or_default().split_inclusive('\n') {
        if line.starts_with(&prefix) {
            is_past = true;
            if name(line).is_none_or(|name| !new.contains(&name)) {
                profile.push(format!("{}{end}", line.trim_end()));
            }
        } else if is_past || line.trim().is_empty() {
            after.push_str(line);
        } else {
            before.push_str(line);
        }
    }
    profile.sort();
    ini::set_body(text, SECTION, &[before, profile.concat(), after].concat())
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::json;

    use crate::packs::{
        config_folder,
        pads::{
            PadOutcome, generate, restore,
            scenarios::{DS4, LONG, Played, Step, XBOX},
        },
    };

    const FILE: &str = "qt-config.ini";
    const GUID: &str = "03008fe54c050000cc09000000006800";

    fn value(text: &str, name: &str) -> String {
        let line = text.lines().find_map(|line| line.strip_prefix(&format!("{name}=")));
        line.unwrap_or_else(|| panic!("no {name}")).to_owned()
    }

    fn know(pc: &Played, mapping: &str) {
        let pad = json!({"vendor": DS4.ids.0, "product": DS4.ids.1, "guid": GUID, "name": "PS4 Controller",
            "path": "/fake/1", "address": "02:00:00:00:00:01", "axes": 6,
            "mapping": format!("{GUID},PS4 Controller,{mapping}")});
        pc.server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": [pad]})).unwrap();
    }

    fn set_up(pc: &Played) -> PadOutcome {
        let until = crate::foundation::worker::Deadline::after(LONG);
        generate(&pc.server.app, &pc.pack, 1, &pc.pad(1, &DS4, 0), &until).unwrap()
    }

    // As the owner's own mapping of a DualShock 4 was written by Azahar, on both systems.
    #[test]
    fn a_pad_is_written_as_azahar_writes_it() {
        for system in [Os::Linux, Os::Windows] {
            let pc = Played::on("azahar", system);
            crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
            let first = pc.text(FILE);
            know(
                &pc,
                "a:b0,back:b4,dpup:b11,dpleft:h0.8,lefttrigger:a4,righttrigger:b7,leftx:a0,lefty:a1,rightx:a2,",
            );
            assert!(matches!(set_up(&pc), PadOutcome::Written(_)));
            let text = pc.text(FILE);
            let of = |name: &str| value(&text, &format!(r"profiles\1\{name}"));
            assert_eq!(of("button_a"), format!("\"button:0,engine:sdl,guid:{GUID},port:0\""));
            assert_eq!(of(r"button_a\default"), "false");
            assert_eq!(of("button_up"), format!("\"button:11,engine:sdl,guid:{GUID},port:0\""));
            assert_eq!(of("button_left"), format!("\"direction:left,engine:sdl,guid:{GUID},hat:0,port:0\""));
            assert_eq!(
                of("button_zl"),
                format!("\"axis:4,direction:+,engine:sdl,guid:{GUID},port:0,threshold:0.5\"")
            );
            let half = |axis, sign, threshold| {
                format!(
                    "axis$0{axis}$1direction$0{sign}$1engine$0sdl$1guid$0{GUID}$1port$00$1threshold$0{threshold}"
                )
            };
            let (down, left) = (half(1, '+', "0.5"), half(0, '-', "-0.5"));
            let (right, up) = (half(0, '+', "0.5"), half(1, '-', "-0.5"));
            assert_eq!(
                of("circle_pad"),
                format!(
                    "\"down:{down},engine:analog_from_button,left:{left},modifier_scale:0.680000,right:{right},up:{up}\""
                )
            );
            assert!(!text.contains("c_stick"), "half a stick is none");

            // Every line that was there is there still, in its section.
            let kept: Vec<_> = text.lines().filter(|line| first.lines().any(|old| old == *line)).collect();
            assert_eq!(kept, first.lines().collect::<Vec<_>>());
            assert!(text.find(r"profiles\1\button_a=") < text.find(r"profiles\size="));
            assert_eq!(set_up(&pc), PadOutcome::Nothing, "twice is once");
        }
    }

    #[test]
    fn the_profile_in_use_is_the_one_that_changes() {
        let text = "[Controls]\r\nprofile=1\r\nprofiles\\1\\button_a=\"mine\"\r\nprofiles\\2\\name=B\r\nprofiles\\size=2\r\n\r\n[UI]\r\n";
        let new = super::with_lines(text, &["button_a=\"x\"".to_owned()]);
        assert_eq!(
            new,
            text.replace("profiles\\2\\name", "profiles\\2\\button_a=\"x\"\r\nprofiles\\2\\name")
        );
        // A file Azahar has not written yet.
        let new = super::with_lines("[UI]\nx=1\n", &["button_a=1".to_owned()]);
        assert_eq!(new, "[UI]\nx=1\n\n[Controls]\nprofiles\\1\\button_a=1\n");
    }

    #[test]
    fn a_mapping_made_by_hand_is_given_back() {
        let pc = Played::on("azahar", Os::Linux);
        let (app, until) = (&pc.server.app, crate::foundation::worker::Deadline::after(LONG));
        let give = |block: &str| restore(app, &pc.pack, 1, &pc.pad(1, &DS4, 0), block, &until).unwrap();
        assert_eq!(give("[Other]\nx=1\n"), None);
        assert!(matches!(give("profiles\\3\\button_a=\"mine\"\n"), Some(PadOutcome::Written(_))));
        assert_eq!(value(&pc.text(FILE), r"profiles\1\button_a"), "\"mine\"");
    }

    #[test]
    fn only_player_1_is_in_it() {
        let mut pc = Played::on("azahar", Os::Windows);
        let first = pc.text(FILE);
        pc.step(&Step::Set(2, &XBOX, 0));
        assert_eq!(pc.text(FILE), first);
        assert!(
            !config_folder(&pc.server.app, &pc.pack).unwrap().join("qt-config.ini.bak-ctrlmodel").exists()
        );
    }
}
