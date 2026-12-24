use std::fs;

use platform::{DeviceId, PadInfo};
use serde_json::json;

use super::{
    super::{
        Tile, launch_plan, launcher_here, pack,
        testing::{catalog, console, id, shipped, write_local},
        write_seed,
    },
    *,
};
use crate::{emulators::testing::pretend_installed, server::testing::TestServer};

const LONG: std::time::Duration = std::time::Duration::from_secs(60);

enum Step {
    Set(u8),
    Free(u8),
}
use Step::{Free, Set};

/// What each recorded scenario asks. The settings are those of the pack before the first step.
const SCENARIOS: [(&str, &[Step]); 20] = [
    ("one-ds4", &[Set(1)]),
    ("one-xbox", &[Set(1)]),
    ("one-dualsense", &[Set(1)]),
    ("ds4-in-slot-2", &[Set(2)]),
    ("two-ds4", &[Set(1), Set(2)]),
    ("two-mixed", &[Set(1), Set(2)]),
    ("three-mixed", &[Set(1), Set(2), Set(3)]),
    ("four-ds4", &[Set(1), Set(2), Set(3), Set(4)]),
    ("four-mixed", &[Set(1), Set(2), Set(3), Set(4)]),
    ("slot-3-only", &[Set(3)]),
    ("slot-4-only", &[Set(4)]),
    ("unplug-player-2", &[Set(1), Set(2), Free(2)]),
    ("unplug-then-replug", &[Set(1), Set(2), Free(2), Set(2)]),
    ("idempotence-ds4", &[Set(1), Set(1)]),
    ("four-then-one-ds4", &[Set(1), Set(2), Set(3), Set(4), Free(4), Free(3), Free(2)]),
    ("rpcs3-player-2-null", &[Set(2)]),
    ("unknown-pad", &[Set(1)]),
    // The switch is the caller's: with it off, nothing is asked here.
    ("autoconfig-off", &[]),
    ("autoconfig-off-dolphin-only", &[Set(1)]),
    ("autoconfig-turned-off-after", &[Set(1), Set(2), Free(4), Free(3), Free(2), Free(1)]),
];

fn pad(server: &TestServer, player: u8) -> ConnectedPad {
    let device = server.app.machine.pad_reader.pads().remove(0);
    ConnectedPad {
        key: device.address.clone().unwrap(),
        label: "Pad".into(),
        player: Some(player),
        sdl_name: None,
        twin: 0,
        device,
    }
}

struct Nes {
    server: TestServer,
    pack: Arc<Pack>,
    file: PathBuf,
}

impl Nes {
    fn on(system: Os) -> Self {
        let server = shipped(system);
        write_seed(&server.app, &id("nes"), &[]).unwrap();
        let pack = pack(&server.app, &id("nes")).unwrap();
        let file = target(&server.app, &pack).unwrap();
        let nes = Self { server, pack, file };
        nes.sdl_lists(&json!([seen(DUALSENSE, "a:b0,")]));
        nes
    }

    fn sdl_lists(&self, pads: &serde_json::Value) {
        self.server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": pads})).unwrap();
    }

    fn set(&self, player: u8) -> PadOutcome {
        let pad = pad(&self.server, player);
        generate(&self.server.app, &self.pack, player, &pad, &Deadline::after(LONG)).unwrap()
    }

    fn free(&self, player: u8) -> Vec<String> {
        release(&self.server.app, &self.pack, player, &[], &Deadline::after(LONG)).unwrap()
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.file).unwrap()
    }
}

/// A pad in the answer of an SDL2.
fn seen(model: (u16, u16), buttons: &str) -> serde_json::Value {
    let guid = "05000000000000000000000000006800";
    let mapping = if buttons.is_empty() { String::new() } else { format!("{guid},Pad,{buttons}") };
    json!({"vendor": model.0, "product": model.1, "guid": guid, "name": "Pad", "path": "", "address": null,
        "axes": 6, "mapping": mapping})
}

// spec 06 R56
#[test]
fn a_pad_whose_buttons_nobody_knows_is_not_guessed() {
    let nes = Nes::on(Os::Linux);
    let seed = nes.text();
    nes.sdl_lists(&json!([seen(DUALSENSE, "")]));
    assert!(matches!(nes.set(1), PadOutcome::Skipped(_)));
    nes.server.pc().refuse("sdl", true);
    let pad = pad(&nes.server, 2);
    let asked = generate(&nes.server.app, &nes.pack, 2, &pad, &Deadline::after(LONG));
    assert_eq!(nes.text(), seed);
    // The answer of a moment ago may still be known. What counts is that nothing was written.
    drop(asked);
}

// spec 07 R53
#[test]
fn the_twenty_scenarios_give_the_bytes_of_the_present_editions() {
    for (system, folder) in [(Os::Linux, "linux"), (Os::Windows, "windows")] {
        let fixtures = catalog().join("nes/tests/fixtures").join(folder);
        assert_eq!(fs::read_dir(&fixtures).unwrap().count(), SCENARIOS.len());
        for (name, steps) in &SCENARIOS {
            let nes = Nes::on(system);
            for step in *steps {
                match step {
                    Set(player) => drop(nes.set(*player)),
                    Free(player) => drop(nes.free(*player)),
                }
            }
            let expected = fs::read_to_string(fixtures.join(name).join("nes.cfg")).unwrap();
            assert_eq!(nes.text(), expected, "{folder}/{name}");
        }
    }
}

#[test]
fn what_was_done_is_told_and_the_first_file_is_kept() {
    let nes = Nes::on(Os::Linux);
    let seed = nes.text();
    assert_eq!(nes.set(1), PadOutcome::Written("nes: configured P1".into()));
    assert_eq!(nes.set(1), PadOutcome::Nothing);
    assert_eq!(nes.set(3), PadOutcome::Nothing, "two players at most");
    assert_eq!(nes.set(2), PadOutcome::Written("nes: configured P2".into()));
    assert_eq!(nes.free(2), ["nes: released P2"]);
    assert_eq!(nes.free(2), Vec::<String>::new());
    assert_eq!(fs::read_to_string(backup::beside(&nes.file, BACKUP)).unwrap(), seed);

    fs::remove_file(&nes.file).unwrap();
    assert_eq!(nes.set(1), PadOutcome::Nothing, "not installed");
    assert!(!nes.file.exists());
}

// spec 07 R52
#[test]
fn a_late_one_writes_nothing() {
    let nes = Nes::on(Os::Linux);
    let seed = nes.text();
    let pad = pad(&nes.server, 1);
    let late = Deadline::after(LONG);
    late.close();
    let outcome = generate(&nes.server.app, &nes.pack, 1, &pad, &late).unwrap();
    assert!(matches!(outcome, PadOutcome::Skipped(_)));
    assert_eq!(nes.text(), seed);
    assert!(!backup::beside(&nes.file, BACKUP).exists());
}

// spec 07 R51
#[test]
fn a_captured_block_is_given_back_as_it_was_and_to_another_player() {
    for system in [Os::Linux, Os::Windows] {
        let nes = Nes::on(system);
        let (app, late) = (&nes.server.app, Deadline::after(LONG));
        assert_eq!(capture(app, &nes.pack, 1).unwrap().is_some(), nes.text().contains("input_player1_"));
        nes.set(1);
        let written = nes.text().replace("input_player1_b_btn = \"0\"", "input_player1_b_btn = \"9\"");
        fs::write(&nes.file, &written).unwrap();
        let block = capture(app, &nes.pack, 1).unwrap().unwrap();
        restore(app, &nes.pack, 1, &block, &late).unwrap();
        assert_eq!(nes.text(), written);

        restore(app, &nes.pack, 2, &format!("{block}video_driver = \"x\"\n"), &late).unwrap();
        let text = nes.text();
        assert!(
            text.contains("input_player2_joypad_index = \"1\"")
                && text.contains("input_player2_b_btn = \"9\"")
        );
        assert!(!text.contains("video_driver = \"x\""), "only the lines of a pad");
        assert_eq!(capture(app, &nes.pack, 2).unwrap().unwrap(), block);
    }
}

// spec 07 R48
#[test]
fn the_lines_stand_before_the_first_include() {
    let text = "a = 1\n\n  #include \"x.cfg\"\nb = \"c:\\d\"\n#include \"y.cfg\"\n";
    let new = retroarch::set_up(text, 1).unwrap();
    assert!(new.starts_with("a = 1\n\ninput_player1_joypad_index = \"0\"\n"));
    assert!(
        new.ends_with("_minus_axis = \"-3\"\n\n  #include \"x.cfg\"\nb = \"c:\\d\"\n#include \"y.cfg\"\n")
    );
    let owned =
        "input_player1_a_btn = \"3\"\ninput_player1_analog_dpad_mode = \"1\"\ninput_player11_a_btn = \"3\"\n";
    assert_eq!(
        retroarch::without(owned, 1).unwrap(),
        "input_player1_analog_dpad_mode = \"1\"\ninput_player11_a_btn = \"3\"\n"
    );
    assert!(retroarch::set_up("", 2).unwrap().starts_with("input_player2_joypad_index = \"1\"\n"));
}

#[test]
fn a_settings_folder_that_leads_elsewhere_is_refused() {
    let nes = Nes::on(Os::Linux);
    let outside = tempfile::tempdir().unwrap();
    let folder = nes.file.parent().unwrap();
    fs::rename(folder, outside.path().join("moved")).unwrap();
    files::link_dir(folder, &outside.path().join("moved")).unwrap();
    let before = nes.text();
    let pad = pad(&nes.server, 1);
    assert!(generate(&nes.server.app, &nes.pack, 1, &pad, &Deadline::after(LONG)).is_err());
    assert_eq!(nes.text(), before);
}

#[test]
fn only_packs_that_set_pads_up_are_asked_in_their_order() {
    let server = shipped(Os::Linux);
    let pads = |order: serde_json::Value| json!({"maxPlayers": 2, "strategy": "retroarch", "target": ["x.cfg"], "order": order});
    for (name, order) in [("zz", json!(5)), ("bb", json!(20))] {
        write_local(
            &server,
            name,
            &console(name, json!({"config": {"dest": "@HOME@/.config/x"}, "controllers": pads(order)})),
        );
    }
    write_local(
        &server,
        "off",
        &console("off", json!({"controllers": {"maxPlayers": 2, "strategy": "none"}})),
    );
    let ids: Vec<String> = profiled(&server.app).iter().map(|pack| pack.id.to_string()).collect();
    let place = |id: &str| ids.iter().position(|it| it == id);
    assert!(place("zz") < place("bb") && place("zz").is_some());
    assert!(place("nes").is_some(), "one without an order is last, never missing");
    assert_eq!((place("off"), place("ppsspp")), (None, None));
}

// spec 07 R50
#[test]
fn a_replaced_pack_is_asked_only_while_its_tile_is_there() {
    let server = shipped(Os::Linux);
    let more = json!({"supersededBy": ["nes"], "config": {"dest": "@HOME@/.config/x"}, "controllers":
        {"maxPlayers": 2, "strategy": "retroarch", "target": ["x.cfg"]}});
    write_local(&server, "old", &console("old", more));
    let is_asked = || profiled(&server.app).iter().any(|pack| pack.id == id("old"));
    assert!(!is_asked());
    let grid = server.app.paths.config_file("systems.json");
    fs::write(&grid, r#"[{"id": "old", "type": "emulator", "label": "Old", "path": "/bin/old"}]"#).unwrap();
    assert!(is_asked());
    fs::write(&grid, "[{").unwrap();
    assert!(is_asked(), "a grid that cannot be read leaves nobody out");
}

// ---- the numbers of the pads on Windows

const DUALSENSE: (u16, u16) = (0x054c, 0x0ce6);

fn connected(player: u8, model: (u16, u16), address: Option<&str>, slot: Option<u8>) -> ConnectedPad {
    let driver = if slot.is_some() { "78" } else { "68" };
    let base = TestServer::start().app.machine.pad_reader.pads().remove(0);
    let device = PadInfo {
        device: DeviceId(format!("sdl{player}")),
        vendor: model.0,
        product: model.1,
        address: address.map(str::to_owned),
        guid: format!("0500000000000000000000000000{driver}00"),
        xinput_slot: slot,
        ..base
    };
    ConnectedPad {
        key: String::new(),
        label: String::new(),
        player: Some(player),
        sdl_name: None,
        twin: 0,
        device,
    }
}

fn numbers(pads: &[ConnectedPad], order: &[retroarch::Numbered]) -> Vec<usize> {
    retroarch::numbers(pads, order).into_values().collect()
}

const XBOX: (u16, u16) = (0x045e, 0x0b13);
const UNKNOWN: retroarch::Numbered = retroarch::Numbered { address: None, model: None };

#[test]
fn a_pad_has_the_number_of_the_emulator_s_own_sdl() {
    let sony = retroarch::Numbered { address: None, model: Some(DUALSENSE) };
    let two = [connected(1, XBOX, None, Some(0)), connected(2, DUALSENSE, None, None)];
    assert_eq!(numbers(&two, &[sony, UNKNOWN]), [1, 0]);
    assert_eq!(numbers(&two, &retroarch::usual_order(&two)), [1, 0], "Sony first, when it was not asked");

    let twins = [connected(1, DUALSENSE, Some("a"), None), connected(2, DUALSENSE, Some("b"), None)];
    let at = |address: &str| retroarch::Numbered { address: Some(address.into()), model: Some(DUALSENSE) };
    assert_eq!(numbers(&twins, &[at("b"), at("a")]), [1, 0]);

    // The one that left and came back has the first slot again, and is player 2.
    let back = [connected(1, XBOX, None, Some(1)), connected(2, XBOX, None, Some(0))];
    assert_eq!(numbers(&back, &[UNKNOWN, UNKNOWN]), [1, 0]);
    assert_eq!(numbers(&back, &retroarch::usual_order(&back)), [1, 0]);
    assert_eq!(numbers(&two[..1], &retroarch::usual_order(&two[..1])), [0]);
}

fn plan(nes: &Nes) -> LaunchPlan {
    pretend_installed(&nes.server.app, &nes.pack.id);
    let tile = Tile::of_pack(&nes.pack, launcher_here(&nes.server.app, &nes.pack));
    launch_plan(&nes.server.app, &tile, None).unwrap()
}

#[test]
fn the_numbers_are_written_on_windows_only() {
    for (system, expected) in [(Os::Windows, "\"1\""), (Os::Linux, "\"0\"")] {
        let nes = Nes::on(system);
        nes.set(1);
        nes.set(2);
        nes.server.pc().refuse("sdl", true);
        let pads = [connected(1, XBOX, None, Some(0)), connected(2, DUALSENSE, None, None)];
        renumber(&nes.server.app, &mut plan(&nes), &pads, &Deadline::after(LONG)).unwrap();
        assert!(nes.text().contains(&format!("input_player1_joypad_index = {expected}\n")));
    }
}

#[test]
fn the_numbers_are_those_the_emulator_s_own_sdl_gives() {
    let nes = Nes::on(Os::Windows);
    nes.set(1);
    nes.set(2);
    let pads = [connected(1, XBOX, None, Some(0)), connected(2, DUALSENSE, None, None)];
    let number = || {
        renumber(&nes.server.app, &mut plan(&nes), &pads, &Deadline::after(LONG)).unwrap();
        nes.text().contains("input_player1_joypad_index = \"0\"\n")
    };
    nes.sdl_lists(&json!([seen(XBOX, ""), seen(DUALSENSE, "")]));
    assert!(number(), "the Xbox pad first, against the usual order");
    nes.server.pc().refuse("sdl", true);
    assert!(!number(), "the usual order when it cannot be asked");
}

#[test]
fn two_pads_that_come_at_once_both_get_their_lines() {
    let nes = Nes::on(Os::Linux);
    let seed = nes.text();
    for _ in 0..50 {
        fs::write(&nes.file, &seed).unwrap();
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for player in [1, 2] {
                let (gate, nes) = (&gate, &nes);
                scope.spawn(move || {
                    gate.wait();
                    nes.set(player);
                });
            }
        });
        let text = nes.text();
        assert!(text.contains("input_player1_") && text.contains("input_player2_"));
    }
}
