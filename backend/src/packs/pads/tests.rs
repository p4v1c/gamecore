use std::{fs, path::PathBuf, sync::Arc};

use platform::{DeviceId, Os, PadInfo, SdlVersion, files};
use serde_json::json;

use super::{
    super::{
        Tile, backup, config_folder, launch_plan, launcher_here, pack,
        testing::{catalog, id, shipped},
        write_seed,
    },
    scenarios::LONG,
    settings::BACKUP,
    *,
};
use crate::{emulators::testing::pretend_installed, server::testing::TestServer};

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
        Self::or("nes", system)
    }

    /// Another console of RetroArch.
    fn or(console: &str, system: Os) -> Self {
        let server = shipped(system);
        write_seed(&server.app, &id(console), &[]).unwrap();
        let pack = pack(&server.app, &id(console)).unwrap();
        let file = config_folder(&server.app, &pack).unwrap().join(format!("{console}.cfg"));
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

/// One console for each number of players: the lines of the others differ in nothing else.
const RECORDED: [&str; 3] = ["pcengine", "nes", "dreamcast"];

// spec 07 R53
#[test]
fn the_twenty_scenarios_give_the_bytes_of_the_present_editions() {
    for console in RECORDED {
        for folder in ["linux", "windows"] {
            let fixtures = catalog().join(console).join("tests/fixtures").join(folder);
            assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 20);
        }
        scenarios::replay(console);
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

fn block_of(nes: &Nes, player: u8) -> String {
    retroarch::block_of(&nes.text(), player).unwrap()
}

// spec 07 R51
#[test]
fn a_captured_block_is_given_back_as_it_was_and_to_another_player() {
    for system in [Os::Linux, Os::Windows] {
        let nes = Nes::on(system);
        let (app, late) = (&nes.server.app, Deadline::after(LONG));
        assert_eq!(!block_of(&nes, 1).is_empty(), nes.text().contains("input_player1_"));
        nes.set(1);
        let written = nes.text().replace("input_player1_b_btn = \"0\"", "input_player1_b_btn = \"9\"");
        fs::write(&nes.file, &written).unwrap();
        let block = block_of(&nes, 1);
        restore(app, &nes.pack, 1, &pad(&nes.server, 1), &block, &late).unwrap();
        assert_eq!(nes.text(), written);

        restore(app, &nes.pack, 2, &pad(&nes.server, 2), &format!("{block}video_driver = \"x\"\n"), &late)
            .unwrap();
        let text = nes.text();
        assert!(
            text.contains("input_player2_joypad_index = \"1\"")
                && text.contains("input_player2_b_btn = \"9\"")
        );
        assert!(!text.contains("video_driver = \"x\""), "only the lines of a pad");
        assert_eq!(block_of(&nes, 2), block);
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
        renumber(&nes.server.app, &plan(&nes), &pads, &Deadline::after(LONG)).unwrap();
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
        renumber(&nes.server.app, &plan(&nes), &pads, &Deadline::after(LONG)).unwrap();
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

// ---- the engine, by the code of an invented emulator

/// It has a file for each player, which may not exist yet, and one for all of them.
struct Invented;

impl PadCode for Invented {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let player = pad.player;
        let Some(inputs) = pad.inputs()? else { return Ok(Answer::Skipped("unknown".into())) };
        let seen = pad.seen_by(SdlVersion::Sdl2)?.map(|seen| seen.axes);
        let text = format!("{} {seen:?} {:?}\n", inputs.guid, inputs.button("a"));
        settings.write(&format!("profiles/{player}.ini"), text)?;
        settings.change("nes.cfg", |text| Ok(format!("{text}# {player}\n")))?;
        assert!(!settings.change("absent.ini", |_| panic!("it is not there"))?);
        Ok(Answer::Done)
    }
}

fn set_up_by_invented(nes: &Nes, deadline: &Deadline) -> Result<Option<PadOutcome>> {
    let pad = pad(&nes.server, 1);
    let pad = Pad::new(&nes.server.app, &nes.pack, 1, &pad);
    let work = |settings: &mut Settings<'_>| Invented.set_up(settings, &pad).map(Some);
    set_up(&nes.server.app, &nes.pack, &pad, deadline, "done".into(), work)
}

#[test]
fn several_files_are_written_together_and_a_new_one_is_made() {
    let nes = Nes::on(Os::Linux);
    pretend_installed(&nes.server.app, &nes.pack.id);
    let before = nes.text();
    let new = nes.file.with_file_name("profiles").join("1.ini");

    let late = Deadline::after(LONG);
    late.close();
    assert!(matches!(set_up_by_invented(&nes, &late).unwrap(), Some(PadOutcome::Skipped(_))));
    assert!(!new.exists() && nes.text() == before, "all of them or none");

    let written = set_up_by_invented(&nes, &Deadline::after(LONG)).unwrap();
    assert_eq!(written, Some(PadOutcome::Written("done".into())));
    assert!(fs::read_to_string(&new).unwrap().ends_with(" Some(6) Some(0)\n"));
    assert_eq!(nes.text(), format!("{before}# 1\n"), "changed once, though it was computed twice");
    assert!(!backup::beside(&new, BACKUP).exists(), "there was nothing to keep");
    assert_eq!(fs::read_to_string(backup::beside(&nes.file, BACKUP)).unwrap(), before);
}

// spec 06 R60
#[test]
fn an_sdl_that_cannot_be_asked_changes_nothing_and_is_an_error() {
    let nes = Nes::on(Os::Linux);
    pretend_installed(&nes.server.app, &nes.pack.id);
    let before = nes.text();
    nes.server.pc().refuse("sdl", true);
    assert!(set_up_by_invented(&nes, &Deadline::after(LONG)).is_err());
    assert_eq!(nes.text(), before);
}

#[test]
fn a_removed_emulator_that_left_its_settings_is_not_a_failure() {
    let nes = Nes::on(Os::Windows);
    let before = nes.text();
    assert_eq!(set_up_by_invented(&nes, &Deadline::after(LONG)).unwrap(), Some(PadOutcome::Nothing));
    assert_eq!(nes.text(), before);
}

#[test]
fn a_file_outside_the_settings_folder_is_refused() {
    let nes = Nes::on(Os::Linux);
    let mut settings = Settings::of(&nes.server.app, &nes.pack).unwrap();
    assert_eq!(settings.read("nes.cfg").unwrap(), Some(nes.text().as_str()));
    for name in ["../x.ini", "/etc/x", "a/../../x"] {
        assert!(settings.write(name, String::new()).is_err(), "{name}");
    }
    assert!(settings.seed("nes.cfg").unwrap().is_some_and(|seed| seed == nes.text()));
    assert_eq!(settings.seed("other.cfg").unwrap(), None);
}
