//! Snes9x reads its pads two ways, in one `snes9x.conf`.
//!
//! On Linux, by the numbers of its own SDL2, in one `[Joypad N]` for each player. On Windows, by the old
//! joystick API and no SDL at all: `(J0)Button 1` is button 1 of that API's joystick 0. That number belongs to
//! what is plugged in at that moment, and Snes9x looks once, as it starts: there the players are written just
//! before each game, and nothing when a pad comes.

use std::collections::BTreeMap;

use platform::{Joystick, Os, SdlVersion};
use regex::Regex;

use crate::{
    controllers::{
        ConnectedPad,
        inputs::{Direction, Input, PadInputs},
    },
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Launch, Pad, PadCode, Settings},
    },
};

const PLAYERS: u8 = 2;
/// By place and not by letter: the SNES has its B at the bottom, where SDL has `a`.
const BUTTONS: [(&str, &str); 8] = [
    ("Start", "start"),
    ("Select", "back"),
    ("A", "b"),
    ("B", "a"),
    ("X", "y"),
    ("Y", "x"),
    ("L", "leftshoulder"),
    ("R", "rightshoulder"),
];
/// With the stick that moves the player of a pad without a cross.
const CROSS: [(&str, &str, &str, char); 4] = [
    ("Up", "dpup", "lefty", '-'),
    ("Down", "dpdown", "lefty", '+'),
    ("Left", "dpleft", "leftx", '-'),
    ("Right", "dpright", "leftx", '+'),
];

/// Of the GTK version.
const UNSET: &str = "Unset";
/// Of the Windows version.
const UNASSIGNED: &str = "Unassigned";
const WINDOWS: &str = r"Controls\Win";
/// Windows gives a cross one direction at a time: a diagonal is one of its own, and would release both if it
/// were not bound.
const POINT_OF_VIEW: [(&str, &str); 8] = [
    ("Up", "Up"),
    ("Down", "Down"),
    ("Left", "Left"),
    ("Right", "Right"),
    ("Left+Up", "Up Left"),
    ("Right+Up", "Up Right"),
    ("Right+Down", "Dn Right"),
    ("Left+Down", "Dn Left"),
];

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let unknown =
            || Answer::Skipped(format!("the buttons of {} are not known: map them once", pad.pad.label));
        if settings.system() == Os::Windows {
            // Said when it comes, and not when the game starts.
            return Ok(if pad.plain_inputs()?.is_some() { Answer::Done } else { unknown() });
        }
        let (Some(seen), Some(inputs)) = (pad.seen_by(SdlVersion::Sdl2)?, pad.inputs()?) else {
            return Ok(unknown());
        };
        let of_button = |(key, control)| (key, linux_value(pad.player, seen.axes, inputs.get(control)));
        let of_cross = |(key, control, stick, sign)| {
            let value = match (inputs.get(control), inputs.get(stick)) {
                (None, Some(Input::Axis { index, .. })) => axis(pad.player, index.into(), sign),
                (input, _) => linux_value(pad.player, seen.axes, input),
            };
            (key, value)
        };
        let keys: Vec<_> =
            CROSS.into_iter().map(of_cross).chain(BUTTONS.into_iter().map(of_button)).collect();
        let keys: Vec<_> = keys.iter().map(|(key, value)| (*key, value.as_str())).collect();
        let mut has_section = true;
        settings.change(&settings.target()?, |text| {
            let new = ini::set_keys(text, &joypad(pad.player), &keys);
            has_section = new.is_some();
            Ok(new.unwrap_or_else(|| text.to_owned()))
        })?;
        let missing = || Answer::Skipped(format!("its settings have no [{}]", joypad(pad.player)));
        Ok(if has_section { Answer::Done } else { missing() })
    }

    fn restore(&self, settings: &mut Settings<'_>, pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        // Windows never kept one, and could not use one of Linux.
        let Some(saved) = ini::body(block, &joypad(1)).filter(|_| settings.system() == Os::Linux) else {
            return Ok(None);
        };
        let mine = format!("Joystick {}", pad.player);
        let saved = Regex::new(r"\bJoystick\s+\d+\b")?.replace_all(saved, mine);
        settings.change(&settings.target()?, |text| Ok(ini::set_body(text, &joypad(pad.player), &saved)))?;
        Ok(Some(Answer::Done))
    }

    fn can_release(&self) -> bool {
        true
    }

    /// The next pad gets the number of the one that left, and would play for both.
    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        if settings.system() == Os::Windows {
            return Ok(());
        }
        let keys: Vec<_> = CROSS.iter().map(|it| it.0).chain(BUTTONS.iter().map(|it| it.0)).collect();
        let keys: Vec<_> = keys.into_iter().map(|key| (key, UNSET)).collect();
        settings.change(&settings.target()?, |text| {
            Ok(ini::set_keys(text, &joypad(player), &keys).unwrap_or_else(|| text.to_owned()))
        })?;
        Ok(())
    }

    fn renumber(&self, settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
        if settings.system() != Os::Windows || launch.pads.is_empty() {
            return Ok(());
        }
        let numbers = numbers_of(launch.pads, launch.joysticks());
        if numbers.is_empty() {
            log::warn!("snes9x: no pad found among Windows' joysticks, the players stay as they were");
            return Ok(());
        }
        let mut keys = Vec::new();
        for player in 1..=PLAYERS {
            let pad = launch.pads.iter().find(|pad| pad.player == Some(player));
            let mut bound = BTreeMap::new();
            if let (Some(pad), Some(number)) = (pad, numbers.get(&player)) {
                bound = launch
                    .plain_inputs(pad)?
                    .map(|inputs| windows_values(*number, &inputs))
                    .unwrap_or_default();
                log::info!("snes9x: player {player} is joystick {number}, {} keys", bound.len());
            }
            let every = BUTTONS.iter().chain(&POINT_OF_VIEW).map(|(key, _)| *key);
            keys.extend(every.map(|key| {
                let value = bound.remove(key).unwrap_or_else(|| UNASSIGNED.to_owned());
                (format!("Joypad{player}:{key}"), value)
            }));
        }
        let keys: Vec<_> = keys.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
        settings.change(&settings.target()?, |text| {
            Ok(ini::set_keys(text, WINDOWS, &keys).unwrap_or_else(|| text.to_owned()))
        })?;
        Ok(())
    }
}

fn joypad(player: u8) -> String {
    format!("Joypad {}", player.saturating_sub(1))
}

/// The players have no gap between them, so player 2 holds the second joystick.
fn linux_value(player: u8, axes: u8, input: Option<Input>) -> String {
    match input {
        None => UNSET.to_owned(),
        Some(Input::Button(index)) => format!("Joystick {player} Button {index}"),
        Some(Input::Axis { index, is_negative }) => {
            axis(player, index.into(), if is_negative { '-' } else { '+' })
        }
        // `gtk_control.cpp` makes two axes of each hat, after the real ones: up and down, then left and right.
        Some(Input::Hat { index, direction }) => {
            let (is_across, sign) = match direction {
                Direction::Up => (0, '+'),
                Direction::Down => (0, '-'),
                Direction::Left => (1, '-'),
                Direction::Right => (1, '+'),
            };
            axis(player, u16::from(axes) + u16::from(index) * 2 + is_across, sign)
        }
    }
}

fn axis(player: u8, index: u16, sign: char) -> String {
    format!("Joystick {player} Axis {index} {sign} 40%")
}

fn windows_values(number: u32, inputs: &PadInputs) -> BTreeMap<&'static str, String> {
    let joystick = format!("(J{number:x})");
    let names = BUTTONS.into_iter().chain(CROSS.into_iter().map(|(key, control, ..)| (key, control)));
    let button = |(key, control)| Some((key, format!("{joystick}Button {}", inputs.button(control)?)));
    let mut values: BTreeMap<_, _> = names.filter_map(button).collect();
    match inputs.get("dpup") {
        Some(Input::Hat { .. }) => {
            values.extend(POINT_OF_VIEW.map(|(key, word)| (key, format!("{joystick}POV {word}"))));
        }
        // No cross: the stick.
        None | Some(Input::Axis { .. }) => {
            values.extend(CROSS.map(|(key, ..)| (key, format!("{joystick}{key}"))));
        }
        Some(Input::Button(_)) => {}
    }
    values
}

/// The joystick of each player: the one with the path of his pad. An Xbox pad whose slot the driver did not
/// say is given one in the order of the slots, first of the same model, then any of that driver: Windows shows
/// most of them under other ids.
fn numbers_of(pads: &[ConnectedPad], joysticks: &[Joystick]) -> BTreeMap<u8, u32> {
    let mut pads: Vec<_> = pads
        .iter()
        .filter_map(|pad| Some((&*pad.device.path, (pad.device.vendor, pad.device.product), pad.player?)))
        .collect();
    pads.sort_unstable();
    let is_path = |path: &str, _: (u16, u16), it: &Joystick| it.path.eq_ignore_ascii_case(path);
    let is_model = |_: &str, ids: (u16, u16), it: &Joystick| (it.vendor, it.product) == ids;
    let is_xbox = |path: &str, _: (u16, u16), it: &Joystick| {
        path.starts_with("XInput#") && it.path.to_lowercase().contains("&ig_")
    };
    let mut free = joysticks.to_vec();
    let mut numbers = BTreeMap::new();
    for is_theirs in [&is_path as &dyn Fn(&str, (u16, u16), &Joystick) -> bool, &is_model, &is_xbox] {
        for (path, ids, player) in &pads {
            if numbers.contains_key(player) {
                continue;
            }
            if let Some(at) = free.iter().position(|joystick| is_theirs(path, *ids, joystick)) {
                numbers.insert(*player, free.remove(at).number);
            }
        }
    }
    numbers
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        foundation::worker::Deadline,
        packs::{
            Tile, launch_plan, launcher_here,
            pads::{
                PadOutcome, generate, release, renumber, restore,
                scenarios::{DS4, LONG, Model, Played, UNKNOWN, replay},
            },
        },
    };

    const FILE: &str = "snes9x.conf";
    const X360: (u16, u16) = (0x045e, 0x028e);
    const SERIES: (u16, u16) = (0x045e, 0x0b12);
    const POWER_A: (u16, u16) = (0x20d6, 0x2001);
    /// How Windows shows most pads that its Xbox driver runs.
    const SHOWN: (u16, u16) = (0x045e, 0x02ff);
    const DUALSHOCK: (u16, u16) = (0x054c, 0x09cc);
    const SWITCH: (u16, u16) = (0x057e, 0x2009);
    /// A cheap pad of the shape of a SNES one: its cross is the stick.
    const NO_CROSS: (u16, u16) = (0x0079, 0x0011);

    struct Pc(Played);

    impl Pc {
        fn on(system: Os) -> Self {
            let pc = Played::on("snes9x", system);
            crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
            // The mappings of the release.
            let data = pc.server.app.paths.shipped_data();
            std::fs::create_dir_all(&data).unwrap();
            let shipped = concat!(env!("CARGO_MANIFEST_DIR"), "/data/gamecontrollerdb.txt");
            std::fs::copy(shipped, data.join("gamecontrollerdb.txt")).unwrap();
            Self(pc)
        }

        fn connected(&self, player: u8, ids: (u16, u16), path: &str) -> ConnectedPad {
            let mut pad = self.0.pad(player, &Model { ids, name: Some("Pad"), guid: "" }, 0);
            pad.device.path = path.to_owned();
            pad
        }

        /// Starts a game: the pad of each player, by its model and its path, and the joysticks of Windows.
        fn start(&self, players: &[(u8, (u16, u16), &str)], joysticks: &[(u32, (u16, u16), &str)]) {
            let joysticks: Vec<_> = joysticks
                .iter()
                .map(|(number, ids, path)| json!({"number": number, "vendor": ids.0, "product": ids.1, "path": path}))
                .collect();
            self.0.server.pc().happen("joysticks", &json!({"joysticks": joysticks})).unwrap();
            let app = &self.0.server.app;
            let tile = Tile::of_pack(&self.0.pack, launcher_here(app, &self.0.pack));
            let plan = launch_plan(app, &tile, None).unwrap();
            let pads: Vec<_> = players.iter().map(|(n, ids, path)| self.connected(*n, *ids, path)).collect();
            renumber(app, &plan, &pads, &Deadline::after(LONG)).unwrap();
        }

        fn text(&self) -> String {
            self.0.text(FILE)
        }

        fn values(&self, header: &str, before: &str, keys: &[&str]) -> Vec<String> {
            let text = self.text();
            let value = |key: &&str| ini::value(&text, header, &format!("{before}{key}")).unwrap().to_owned();
            keys.iter().map(value).collect()
        }

        /// The number of the joystick of each player.
        fn numbers(&self) -> Vec<String> {
            let bottom = self.values(WINDOWS, "Joypad", &["1:B", "2:B"]);
            bottom.iter().map(|it| it.split(')').next().unwrap().to_owned()).collect()
        }
    }

    #[test]
    fn the_scenarios_give_the_bytes_of_the_present_linux_edition() {
        replay("snes9x");
    }

    fn on_linux(pc: &Pc, player: u8, model: &Model, mapping: &str, axes: u8) -> PadOutcome {
        let pad = json!({"vendor": model.ids.0, "product": model.ids.1, "guid": model.guid, "name": "",
            "path": format!("/fake/{player}"), "address": null, "axes": axes,
            "mapping": format!("{},Pad,{mapping}", model.guid)});
        pc.0.server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": [pad]})).unwrap();
        let pad = pc.0.pad(player, model, 0);
        generate(&pc.0.server.app, &pc.0.pack, player, &pad, &Deadline::after(LONG)).unwrap()
    }

    /// The mapping of the scenarios names none of the four face buttons.
    #[test]
    fn on_linux_a_button_goes_by_its_place_and_a_missing_cross_is_the_stick() {
        let pc = Pc::on(Os::Linux);
        on_linux(&pc, 2, &DS4, "a:b0,b:b1,x:b2,y:b3,leftshoulder:+a5,leftx:a0,lefty:a1,dpup:h1.1,", 4);
        let keys = ["B", "A", "Y", "X", "L", "R", "Up", "Down", "Left", "Right"];
        assert_eq!(
            pc.values("Joypad 1", "", &keys),
            [
                "Joystick 2 Button 0",
                "Joystick 2 Button 1",
                "Joystick 2 Button 2",
                "Joystick 2 Button 3",
                "Joystick 2 Axis 5 + 40%",
                "Unset",
                "Joystick 2 Axis 6 + 40%",
                "Joystick 2 Axis 1 + 40%",
                "Joystick 2 Axis 0 - 40%",
                "Joystick 2 Axis 0 + 40%",
            ]
        );
    }

    #[test]
    fn on_linux_a_mapping_made_by_hand_goes_to_the_place_of_the_player() {
        let pc = Pc::on(Os::Linux);
        let (app, pad) = (&pc.0.server.app, pc.0.pad(2, &DS4, 0));
        let give = |block: &str| restore(app, &pc.0.pack, 2, &pad, block, &Deadline::after(LONG)).unwrap();
        let mine = "[Joypad 0]\nA = Joystick 1 Button 7\nTurbo A = Keyboard q";
        assert!(matches!(give(mine), Some(PadOutcome::Written(_))));
        assert_eq!(pc.values("Joypad 1", "", &["A", "Turbo A"]), ["Joystick 2 Button 7", "Keyboard q"]);
        assert_eq!(pc.values("Joypad 0", "", &["A"]), ["Unset"]);
        assert_eq!(give("[Input]\nx = 1\n"), None);
    }

    /// B A Y X L R Select Start, as the pad counts them: a DualShock 4's cross is 0 for SDL and 1 here.
    #[test]
    fn on_windows_the_buttons_have_the_numbers_of_the_pad_itself() {
        for (ids, numbers) in [
            (X360, [0, 1, 2, 3, 4, 5, 6, 7]),
            (DUALSHOCK, [1, 2, 0, 3, 4, 5, 8, 9]),
            (SWITCH, [0, 1, 2, 3, 4, 5, 8, 9]),
        ] {
            let pc = Pc::on(Os::Windows);
            pc.start(&[(1, ids, "x")], &[(3, ids, "X")]);
            let keys = ["B", "A", "Y", "X", "L", "R", "Select", "Start"];
            let expected = numbers.map(|number| format!("(J3)Button {number}"));
            assert_eq!(pc.values(WINDOWS, "Joypad1:", &keys), expected, "{ids:x?}");
        }
    }

    #[test]
    fn on_windows_a_cross_has_its_diagonals_and_a_stick_has_none() {
        let pc = Pc::on(Os::Windows);
        pc.start(&[(1, DUALSHOCK, ""), (2, NO_CROSS, "")], &[(10, DUALSHOCK, "a"), (0, NO_CROSS, "b")]);
        let keys = ["Up", "Left", "Left+Up", "Right+Up", "Right+Down", "Left+Down"];
        assert_eq!(
            pc.values(WINDOWS, "Joypad1:", &keys),
            [
                "(Ja)POV Up",
                "(Ja)POV Left",
                "(Ja)POV Up Left",
                "(Ja)POV Up Right",
                "(Ja)POV Dn Right",
                "(Ja)POV Dn Left",
            ]
        );
        assert_eq!(pc.values(WINDOWS, "Joypad2:", &keys[..3]), ["(J0)Up", "(J0)Left", "Unassigned"]);
    }

    /// Windows gives a pad the number it had the other day, and shows most Xbox ones under other ids.
    #[test]
    fn on_windows_each_player_has_the_number_of_his_own_pad() {
        const DRIVER: &str = r"\\?\hid#&ig_00#";
        let pc = Pc::on(Os::Windows);
        pc.start(
            &[(1, DUALSHOCK, "RED"), (2, DUALSHOCK, "blue")],
            &[(1, DUALSHOCK, "BLUE"), (4, DUALSHOCK, "red")],
        );
        assert_eq!(pc.numbers(), ["(J4", "(J1"]);
        // Player 1's slept and came back: Windows had given its number to the other.
        pc.start(
            &[(1, SERIES, "XInput#0"), (2, SERIES, "XInput#1")],
            &[(0, SHOWN, "XInput#1"), (4, SHOWN, "XInput#0")],
        );
        assert_eq!(pc.numbers(), ["(J4", "(J0"]);
        // A driver that does not say the slots: the 360 is itself, the two others are not.
        let shown = [(0, X360, DRIVER), (1, SHOWN, DRIVER), (2, SHOWN, DRIVER)];
        pc.start(&[(1, POWER_A, "XInput#0"), (2, X360, "XInput#1"), (3, SERIES, "XInput#2")], &shown);
        assert_eq!(pc.numbers(), ["(J1", "(J0"]);
        assert_eq!(pc.values(WINDOWS, "Joypad1:", &["A"]), ["(J1)Button 1"], "one layout for them all");
    }

    #[test]
    fn on_windows_only_the_buttons_are_written_and_a_player_who_left_has_none() {
        let pc = Pc::on(Os::Windows);
        let others = |text: &str| -> Vec<String> {
            let is_other = |line: &&str| !line.starts_with("Joypad") || line.contains("Enabled");
            text.lines().filter(is_other).map(str::to_owned).collect()
        };
        let seed = others(&pc.text());
        pc.start(&[(1, DUALSHOCK, "a"), (2, DUALSHOCK, "b")], &[(0, DUALSHOCK, "a"), (1, DUALSHOCK, "b")]);
        pc.start(&[(1, DUALSHOCK, "b")], &[(1, DUALSHOCK, "b")]);
        assert_eq!(
            pc.values(WINDOWS, "", &["Joypad1:B", "Joypad2:B", "Joypad2:Up"]),
            ["(J1)Button 1", "Unassigned", "Unassigned"]
        );
        assert_eq!(others(&pc.text()), seed);
        let before = pc.text();
        pc.start(&[(1, DUALSHOCK, "b")], &[]);
        assert_eq!(pc.text(), before, "Windows did not answer: the pads of last time");
    }

    #[test]
    fn on_windows_a_pad_nobody_knows_is_said_when_it_comes_and_nothing_is_written() {
        let pc = Pc::on(Os::Windows);
        let seed = pc.text();
        let set = |model: &Model| {
            let pad = pc.0.pad(1, model, 0);
            generate(&pc.0.server.app, &pc.0.pack, 1, &pad, &Deadline::after(LONG)).unwrap()
        };
        assert!(matches!(set(&UNKNOWN), PadOutcome::Skipped(_)));
        assert_eq!(set(&DS4), PadOutcome::Nothing);
        assert_eq!(
            release(&pc.0.server.app, &pc.0.pack, 1, &[], &Deadline::after(LONG)).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(pc.text(), seed);
        pc.start(&[(1, UNKNOWN.ids, "a")], &[(0, UNKNOWN.ids, "a")]);
        assert_eq!(pc.numbers(), ["Unassigned", "Unassigned"]);
    }
}
