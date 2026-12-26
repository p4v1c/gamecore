//! The scenarios recorded from the Python editions, played again: pads come and go, and every file of
//! `tests/fixtures/<system>/<scenario>/` must be what this program writes, to the byte. For the tests of the
//! engine and of every `pads.rs`: `scenarios::replay("gba")`.

use std::{fs, path::Path, sync::Arc, time::Duration};

use platform::{Os, PadInfo, files};
use serde_json::{Value, json};

use super::{
    super::{
        Pack, config_folder, pack,
        testing::{catalog, id, shipped},
        write_seed,
    },
    generate, release,
};
use crate::{
    controllers::ConnectedPad, emulators::testing::pretend_installed, foundation::worker::Deadline,
    server::testing::TestServer,
};

pub const LONG: Duration = Duration::from_secs(60);

/// A pad of the reference PC, as its SDLs were measured.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub ids: (u16, u16),
    /// SDL3's, with the mappings. `None`: nobody knows it.
    pub name: Option<&'static str>,
    /// Of the emulator's own SDL2.
    pub guid: &'static str,
}

pub const DS4: Model =
    Model { ids: (0x054c, 0x09cc), name: Some("PS4 Controller"), guid: "03008fe54c050000cc09000000006800" };
pub const XBOX: Model = Model {
    ids: (0x045e, 0x02fd),
    name: Some("Xbox One Controller"),
    guid: "050018dc5e040000fd02000003090000",
};
pub const DUALSENSE: Model = Model {
    ids: (0x054c, 0x0ce6),
    name: Some("DualSense Wireless Controller"),
    guid: "030000004c050000e60c000011810000",
};
pub const UNKNOWN: Model = Model { ids: (0x1d79, 0x0f0f), name: None, guid: "" };

pub enum Step {
    /// The player, the pad, and how many of the same name have a lower place.
    Set(u8, &'static Model, u8),
    /// The player who leaves, and those who stay.
    Free(u8, &'static [u8]),
}
use Step::{Free, Set};

const NAMES: [(&str, &[Step]); 20] = [
    ("one-ds4", &[Set(1, &DS4, 0)]),
    ("one-xbox", &[Set(1, &XBOX, 0)]),
    ("one-dualsense", &[Set(1, &DUALSENSE, 0)]),
    ("ds4-in-slot-2", &[Set(2, &DS4, 0)]),
    ("two-ds4", &[Set(1, &DS4, 0), Set(2, &DS4, 1)]),
    ("two-mixed", &[Set(1, &DS4, 0), Set(2, &XBOX, 0)]),
    ("three-mixed", &[Set(1, &DS4, 0), Set(2, &DUALSENSE, 0), Set(3, &XBOX, 0)]),
    ("four-ds4", &[Set(1, &DS4, 0), Set(2, &DS4, 1), Set(3, &DS4, 2), Set(4, &DS4, 3)]),
    ("four-mixed", &[Set(1, &DS4, 0), Set(2, &XBOX, 0), Set(3, &DUALSENSE, 0), Set(4, &DS4, 1)]),
    ("slot-3-only", &[Set(3, &DS4, 0)]),
    ("slot-4-only", &[Set(4, &XBOX, 0)]),
    ("unplug-player-2", &[Set(1, &DS4, 0), Set(2, &XBOX, 0), Free(2, &[1])]),
    ("unplug-then-replug", &[Set(1, &DS4, 0), Set(2, &DS4, 1), Free(2, &[1]), Set(2, &DS4, 1)]),
    ("idempotence-ds4", &[Set(1, &DS4, 0), Set(1, &DS4, 0)]),
    (
        "four-then-one-ds4",
        &[
            Set(1, &DS4, 0),
            Set(2, &DS4, 1),
            Set(3, &DS4, 2),
            Set(4, &DS4, 3),
            Free(4, &[1, 2, 3]),
            Free(3, &[1, 2]),
            Free(2, &[1]),
        ],
    ),
    // It starts from the files of `tests/before/<system>/rpcs3-player-2-null/`, where a pack has some.
    ("rpcs3-player-2-null", &[Set(2, &DS4, 0)]),
    ("unknown-pad", &[Set(1, &UNKNOWN, 0)]),
    // The switch is the caller's: with it off, nothing is asked here.
    ("autoconfig-off", &[]),
    ("autoconfig-off-dolphin-only", &[Set(1, &DS4, 0)]),
    (
        "autoconfig-turned-off-after",
        &[Set(1, &DS4, 0), Set(2, &XBOX, 0), Free(4, &[]), Free(3, &[]), Free(2, &[]), Free(1, &[])],
    ),
];

/// A pack on an invented PC, with its first settings.
pub struct Played {
    pub server: TestServer,
    pub pack: Arc<Pack>,
    /// What the SDLs list now.
    listed: Vec<(u8, &'static Model)>,
}

impl Played {
    pub fn on(name: &str, system: Os) -> Self {
        let server = shipped(system);
        write_seed(&server.app, &id(name), &[]).unwrap();
        let pack = pack(&server.app, &id(name)).unwrap();
        Self { server, pack, listed: Vec::new() }
    }

    /// The pad of this player, as `controllers` gives it.
    pub fn pad(&self, player: u8, model: &Model, twin: u8) -> ConnectedPad {
        let first = self.server.app.machine.pad_reader.pads().remove(0);
        let device = PadInfo {
            vendor: model.ids.0,
            product: model.ids.1,
            address: Some(address(player)),
            path: format!("/fake/{player}"),
            guid: model.guid.to_owned(),
            name: model.name.unwrap_or("Generic USB Gamepad").to_owned(),
            ..first
        };
        ConnectedPad {
            player: Some(player),
            sdl_name: model.name.map(str::to_owned),
            twin,
            ..ConnectedPad::new(device)
        }
    }

    /// What was said, for the log or for the player.
    pub fn step(&mut self, step: &Step) -> Vec<String> {
        let (app, until) = (&self.server.app, Deadline::after(LONG));
        match step {
            Set(player, model, twin) => {
                self.listed.retain(|(other, _)| other != player);
                self.listed.push((*player, model));
                for version in ["sdl2", "sdl3"] {
                    let pads: Vec<Value> =
                        self.listed.iter().map(|(player, model)| seen(*player, model)).collect();
                    self.server
                        .pc()
                        .happen("sdl-answers", &json!({"version": version, "pads": pads}))
                        .unwrap();
                }
                let pad = self.pad(*player, model, *twin);
                vec![format!("{:?}", generate(app, &self.pack, *player, &pad, &until).unwrap())]
            }
            Free(player, occupied) => {
                self.listed.retain(|(other, _)| other != player);
                release(app, &self.pack, *player, occupied, &until).unwrap()
            }
        }
    }

    /// A file under `config.dest`.
    pub fn text(&self, name: &str) -> String {
        let path = config_folder(&self.server.app, &self.pack).unwrap().join(name);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    fn lay(&self, from: &Path) {
        let to = config_folder(&self.server.app, &self.pack).unwrap();
        for name in files_in(from) {
            fs::create_dir_all(to.join(&name).parent().unwrap()).unwrap();
            files::write_atomically(&to.join(&name), &fs::read(from.join(&name)).unwrap()).unwrap();
        }
    }
}

fn address(player: u8) -> String {
    format!("02:00:00:00:00:{player:02x}")
}

/// The mapping of the recorded SDL: it names no button but those melonDS asks for.
fn seen(player: u8, model: &Model) -> Value {
    let buttons = if model.ids.0 == 0x054c {
        "leftshoulder:b9,rightshoulder:b10,start:b6,back:b4"
    } else {
        "leftshoulder:b6,rightshoulder:b7,start:b11,back:b15"
    };
    let (guid, name) = (model.guid, model.name.unwrap_or_default());
    json!({"vendor": model.ids.0, "product": model.ids.1, "guid": guid, "name": name,
        "path": format!("/fake/{player}"), "address": address(player), "axes": 6,
        "mapping": format!("{guid},{name},{buttons},dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,")})
}

/// Relative, with `/`.
fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            found.extend(files_in(&entry.path()).into_iter().map(|below| format!("{name}/{below}")));
        } else {
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Plays every scenario that has a folder in the pack, on both systems. A fixture of the Python editions has
/// the bare name of a file: give it the folders it has under `config.dest`.
pub fn replay(name: &str) {
    let tests = catalog().join(name).join("tests");
    let mut played = 0;
    for (system, folder) in [(Os::Linux, "linux"), (Os::Windows, "windows")] {
        for entry in fs::read_dir(tests.join("fixtures").join(folder)).into_iter().flatten() {
            let expected = entry.unwrap().path();
            let scenario = expected.file_name().unwrap().to_string_lossy().into_owned();
            let steps = NAMES.iter().find(|(known, _)| *known == scenario);
            let (_, steps) = steps.unwrap_or_else(|| panic!("no scenario is named {scenario}"));
            let mut pc = Played::on(name, system);
            // An emulator with an SDL of its own is asked through it.
            pretend_installed(&pc.server.app, &pc.pack.id);
            pc.lay(&tests.join("before").join(folder).join(&scenario));
            let said: Vec<_> = steps.iter().flat_map(|step| pc.step(step)).collect();
            let recorded = files_in(&expected);
            assert!(!recorded.is_empty(), "{name}/{folder}/{scenario} expects nothing");
            for file in recorded {
                let wanted = fs::read_to_string(expected.join(&file)).unwrap();
                let data = pc.server.app.paths.roots().data.to_string_lossy().into_owned();
                let data = if file.ends_with(".json") { data.replace('\\', r"\\") } else { data };
                let wanted = wanted.replace("@GAMECORE_DATA@", &data);
                assert!(
                    pc.text(&file) == wanted,
                    "{name}/{folder}/{scenario}/{file}: {said:?}\n{}",
                    first_difference(&pc.text(&file), &wanted)
                );
            }
            played += 1;
        }
    }
    assert!(played > 0, "{name} has no recorded scenario");
}

fn first_difference(written: &str, wanted: &str) -> String {
    let (written, wanted): (Vec<_>, Vec<_>) = (written.lines().collect(), wanted.lines().collect());
    let at = (0..written.len().max(wanted.len())).find(|at| written.get(*at) != wanted.get(*at));
    let Some(at) = at else { return "only the ends of the lines differ".to_owned() };
    format!("line {}: written {:?}, expected {:?}", at + 1, written.get(at), wanted.get(at))
}
