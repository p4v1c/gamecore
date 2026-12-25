use std::ffi::OsString;

use platform::Os;

use super::*;
use crate::ports::{
    permission::list_file,
    tests::{Shelf, tile},
};

const ALLOWED: &str = "#!/bin/sh # allowed\n";

fn judged(shelf: &Shelf, tile: &Tile, rom: &Path) -> std::result::Result<Option<LaunchPlan>, String> {
    plan(&shelf.server.app, tile, rom).map_err(|error| {
        assert!(matches!(&error, Error::Refused { status: StatusCode::FORBIDDEN, .. }));
        error.words()
    })
}

fn is_port(shelf: &Shelf, tile: &Tile, rom: &Path) -> bool {
    matches!(judged(shelf, tile, rom), Ok(Some(_)))
}

// spec 02 R54
// spec 05 R62
#[test]
fn a_script_without_the_executable_bit_is_refused() {
    let (shelf, ps3) = (Shelf::on(Os::Linux), tile("rpcs3", "PS3", &["*.iso"]));
    let script = shelf.file("rpcs3/Game.sh", "#!/bin/sh\n");
    let refusal = judged(&shelf, &ps3, &script).unwrap_err();
    assert!(refusal.starts_with("Game is not allowed on this PC."), "{refusal}");
    fs::write(&script, ALLOWED).unwrap();
    assert!(is_port(&shelf, &ps3, &script));
}

#[test]
fn a_port_runs_without_the_emulator() {
    let (shelf, ps3) = (Shelf::on(Os::Linux), tile("rpcs3", "PS3", &["*.iso"]));
    let text = format!("{ALLOWED}# gamecore-saves: ../../ports/U/saves\n");
    let script = shelf.file("rpcs3/Uncharted 1.5.sh", text);
    let plan = judged(&shelf, &ps3, &script).unwrap().unwrap();
    assert_eq!((plan.kind, plan.label.as_str()), (PlanKind::Port, "Uncharted 1.5"));
    assert_eq!((plan.game.game_key.as_str(), plan.game.system_id.as_str()), ("Uncharted 1.5.sh", "rpcs3"));
    assert_eq!(plan.program, Path::new("/usr/bin/env"));
    assert_eq!(plan.args, [OsString::from(&script)]);
    assert_eq!(plan.rom.as_ref(), Some(&script));
    assert!(plan.pack.is_none() && plan.fullscreen.is_none());
    let port = plan.port.unwrap();
    assert_eq!((port.path, port.sha256), (script, None));
    assert_eq!(port.saves, [shelf.data().join("ports/U/saves")]);
}

/// The packs as they are shipped: `gb` has the emulator of `gba`, and nothing is installed here.
#[test]
fn a_console_that_shares_an_emulator_starts_its_ports_without_it() {
    for (system, name) in [(Os::Linux, "Meadow.sh"), (Os::Windows, "Meadow.cmd")] {
        let shelf = Shelf { server: packs::testing::shipped(system) };
        for console in ["gb", "gbc", "gba"] {
            assert!(packs::pack(&shelf.server.app, &packs::testing::id(console)).is_some());
            let tile = tile(console, console, &["*.gb"]);
            let script = shelf.file(&format!("{console}/{name}"), ALLOWED);
            shelf.allow(&script);
            let plan = judged(&shelf, &tile, &script).unwrap().unwrap();
            assert!(plan.kind == PlanKind::Port && plan.pack.is_none(), "{console}");
        }
    }
}

// spec 02 R55
// spec 05 R61
#[test]
fn a_permission_is_for_one_content_one_folder_and_one_name() {
    let shelf = Shelf::on(Os::Windows);
    let (snes, n64) = (tile("snes9x", "SNES", &["*.sfc"]), tile("gopher64", "N64", &["*.z64"]));
    let script = shelf.file("snes9x/Zelda.cmd", "good.exe");
    let refusal = judged(&shelf, &snes, &script).unwrap_err();
    let expected = "Zelda is not allowed on this PC, or its file changed. On the desktop, open “GameCore - Games to \
                    allow”.";
    assert_eq!(refusal, expected);

    shelf.allow(&script);
    let plan = judged(&shelf, &snes, &script).unwrap().unwrap();
    assert_eq!((plan.program.as_path(), plan.args.len()), (script.as_path(), 0));
    assert_eq!(plan.port.unwrap().sha256, Some(Script::open(&script).unwrap().sha256()));

    // The same size and the same date.
    let date = fs::metadata(&script).unwrap().modified().unwrap();
    fs::write(&script, "evil.exe").unwrap();
    File::options().write(true).open(&script).unwrap().set_modified(date).unwrap();
    assert!(!is_port(&shelf, &snes, &script));

    fs::write(&script, "good.exe").unwrap();
    assert!(is_port(&shelf, &snes, &script));
    assert!(!is_port(&shelf, &n64, &shelf.file("gopher64/Zelda.cmd", "good.exe")));
    assert!(!is_port(&shelf, &snes, &shelf.file("snes9x/Other.cmd", "good.exe")));

    for damaged in ["{", "[]", r#"{"snes9x/zelda.cmd": 1}"#, r#"{"snes9x/zelda.cmd": null}"#] {
        fs::write(list_file(&shelf.server.app.paths), damaged).unwrap();
        assert!(!is_port(&shelf, &snes, &script), "{damaged}");
    }
    fs::remove_file(list_file(&shelf.server.app.paths)).unwrap();
    assert!(!is_port(&shelf, &snes, &script));
}

// spec 02 R55
#[test]
fn a_permission_follows_the_players_folder_to_another_disk() {
    let (before, after) = (Shelf::on(Os::Windows), Shelf::on(Os::Windows));
    let snes = tile("snes9x", "SNES", &["*.sfc"]);
    before.allow(&before.file("snes9x/ZELDA.cmd", "good.exe"));
    let script = after.file("snes9x/Zelda.cmd", "good.exe");
    let list = after.server.app.paths.config_file("native-ports.json");
    fs::copy(list_file(&before.server.app.paths), list).unwrap();
    assert!(is_port(&after, &snes, &script));
}

// spec 02 R55
#[test]
fn a_file_too_long_to_be_a_script_is_never_allowed() {
    let (shelf, snes) = (Shelf::on(Os::Windows), tile("snes9x", "SNES", &["*.sfc"]));
    let script = shelf.file("snes9x/Zelda.cmd", vec![b'x'; (1 << 20) + 1]);
    shelf.allow(&script);
    assert!(!is_port(&shelf, &snes, &script));
}

// spec 02 R56
#[test]
fn only_the_suffix_of_a_script_makes_a_port() {
    let shelf = Shelf::on(Os::Linux);
    let snes = tile("snes9x", "SNES", &["*.sfc"]);
    for name in ["Zelda.sfc", "Zelda.sh.sfc", "Zelda", "sh"] {
        let rom = shelf.file(&format!("snes9x/{name}"), ALLOWED);
        assert!(matches!(judged(&shelf, &snes, &rom), Ok(None)), "{name}");
    }
    assert!(is_port(&shelf, &snes, &shelf.file("snes9x/Zelda.SH", ALLOWED)));
    let folder = shelf.data().join("emu/snes9x/Folder.sh");
    fs::create_dir(&folder).unwrap();
    assert!(matches!(judged(&shelf, &snes, &folder), Ok(None)));
    assert!(matches!(judged(&shelf, &snes, &folder.with_file_name("gone.sh")), Ok(None)));

    // A shortcut has a permission too, but its pack starts it.
    let (shelf, pc) = (Shelf::on(Os::Windows), tile("lutris", "PC", &["*.lnk"]));
    let shortcut = shelf.file("lutris/Celeste.lnk", "opens celeste.exe");
    assert!(judged(&shelf, &pc, &shortcut).is_err());
    shelf.allow(&shortcut);
    assert!(matches!(judged(&shelf, &pc, &shortcut), Ok(None)));
}

// spec 02 R58
#[test]
fn a_command_file_is_for_mame_until_it_is_allowed() {
    let shelf = Shelf::on(Os::Windows);
    let arcade = tile("mame", "Arcade", &["*.zip", "*.CMD"]);
    let command = shelf.file("mame/kof98.cmd", "kof98");
    assert!(matches!(judged(&shelf, &arcade, &command), Ok(None)));
    // On another console nothing reads it but Windows.
    assert!(judged(&shelf, &tile("mame", "Arcade", &["*.zip"]), &command).is_err());
    shelf.allow(&command);
    assert!(is_port(&shelf, &arcade, &command));
}

// spec 02 R59
// spec 05 R65
#[test]
fn a_command_file_that_starts_more_than_a_game_is_refused() {
    let line = "kof98 -autoboot_script notes.zip";
    for system in [Os::Linux, Os::Windows] {
        let (shelf, arcade) = (Shelf::on(system), tile("mame", "Arcade", &["*.zip", "*.cmd"]));
        let command = shelf.file("mame/kof98.cmd", line);
        assert!(judged(&shelf, &arcade, &command).is_err());
        assert!(hold(&shelf.server.app, &arcade, &command).is_err());
    }
    let (shelf, snes) = (Shelf::on(Os::Linux), tile("snes9x", "SNES", &["*.sfc"]));
    let refusal = judged(&shelf, &snes, &shelf.file("snes9x/a.cmd", line)).unwrap_err();
    assert_eq!(refusal, "a.cmd asks MAME for more than a game");
}

// spec 02 R60
#[test]
fn a_file_is_checked_again_when_it_is_held() {
    let shelf = Shelf::on(Os::Windows);
    let (arcade, pc) = (tile("mame", "Arcade", &["*.cmd"]), tile("lutris", "PC", &["*.lnk"]));
    let app = &shelf.server.app;
    let command = shelf.file("mame/kof98.cmd", "kof98");
    let shortcut = shelf.file("lutris/Celeste.lnk", "opens celeste.exe");
    shelf.allow(&shortcut);
    assert!(hold(app, &arcade, &command).unwrap().is_some());
    assert!(hold(app, &pc, &shortcut).unwrap().is_some());
    assert!(hold(app, &arcade, &shelf.file("mame/kof98.zip", "")).unwrap().is_none());

    fs::write(&command, "kof98 -console").unwrap();
    fs::write(&shortcut, "opens evil.exe").unwrap();
    for (tile, rom) in [(&arcade, &command), (&pc, &shortcut)] {
        let refusal = hold(app, tile, rom).unwrap_err();
        assert!(refusal.words().ends_with("changed as it started"), "{}", refusal.words());
    }
}

// spec 02 R60
#[test]
fn a_file_that_is_gone_when_it_is_held_is_refused() {
    let (shelf, arcade) = (Shelf::on(Os::Windows), tile("mame", "Arcade", &["*.cmd"]));
    let command = shelf.file("mame/kof98.cmd", "kof98");
    assert!(matches!(judged(&shelf, &arcade, &command), Ok(None)));
    fs::remove_file(&command).unwrap();
    // Another one could come before MAME reads it.
    assert!(hold(&shelf.server.app, &arcade, &command).is_err());
    fs::create_dir(&command).unwrap();
    assert!(hold(&shelf.server.app, &arcade, &command).unwrap().is_none());
}

#[test]
fn the_pack_says_who_runs_the_ports_of_its_console() {
    let shelf = Shelf::on(Os::Linux);
    let mut nes = tile("comet", "Comet", &["*.nes"]);
    nes.others.insert("asUser".into(), true.into());
    let script = shelf.file("comet/Game.sh", ALLOWED);
    assert!(judged(&shelf, &nes, &script).unwrap().unwrap().as_user, "nobody but the owner's tile says it");

    let folder = shelf.server.app.paths.local_packs().join("comet");
    fs::create_dir_all(&folder).unwrap();
    let pack = serde_json::json!({"id": "comet", "kind": "emulator", "label": "Comet", "platform": "X",
        "color": "#00439c", "windows": true, "portsOnly": true, "roms": {"extensions": []},
        "perGame": {"supported": false, "why": "Nobody tried."}});
    fs::write(folder.join("pack.json"), pack.to_string()).unwrap();
    let after = Shelf::on(Os::Linux);
    fs::create_dir_all(after.server.app.paths.local_packs()).unwrap();
    fs::rename(&folder, after.server.app.paths.local_packs().join("comet")).unwrap();
    let script = after.file("comet/Game.sh", ALLOWED);
    assert!(packs::pack(&after.server.app, &PackId::parse("comet").unwrap()).is_some());
    assert!(!judged(&after, &nes, &script).unwrap().unwrap().as_user, "a pack without a launch says no");
}

// spec 02 R65
// spec 05 R62
#[test]
fn a_script_elsewhere_than_in_the_folder_of_the_console_does_not_run() {
    let ps3 = tile("rpcs3", "PS3", &["*.iso"]);
    let shelf = Shelf::on(Os::Linux);
    for place in ["rpcs3/Game/start.sh", "other/start.sh"] {
        let script = shelf.file(place, ALLOWED);
        assert!(matches!(judged(&shelf, &ps3, &script), Ok(None)), "{place}");
    }
    let shelf = Shelf::on(Os::Windows);
    let script = shelf.file("rpcs3/Game/start.cmd", "start");
    assert!(judged(&shelf, &ps3, &script).is_err());
    shelf.allow(&script);
    assert!(matches!(judged(&shelf, &ps3, &script), Ok(None)));
}

#[test]
fn what_the_system_cannot_tell_is_not_allowed() {
    let (shelf, ps3) = (Shelf::on(Os::Linux), tile("rpcs3", "PS3", &["*.iso"]));
    let script = shelf.file("rpcs3/Game.sh", ALLOWED);
    shelf.server.pc().refuse("ports", true);
    assert!(!is_port(&shelf, &ps3, &script));
}

#[test]
fn the_cover_waits_for_what_the_script_says() {
    let (shelf, snes) = (Shelf::on(Os::Windows), tile("snes9x", "SNES", &["*.sfc"]));
    let script = shelf.file("snes9x/Zelda.cmd", "rem gamecore-ready-window: zelda.exe\r\nzelda.exe");
    shelf.allow(&script);
    let port = judged(&shelf, &snes, &script).unwrap().unwrap().port.unwrap();
    assert_eq!(ready(&shelf.server.app, &port).unwrap().wm_class, ["zelda.exe"]);
    fs::write(&script, "rem gamecore-ready-window: other.exe").unwrap();
    assert_eq!(ready(&shelf.server.app, &port), None);
}
