use std::fs;

use crate::bios::{
    place::Outcome,
    tests::{Console, ds_firmware, known_ps2, of, padded, pieces, prod_keys, ps1, zipped},
};

// spec 07 R61
#[test]
fn each_file_lands_where_its_emulator_reads_it_and_the_original_stays() {
    let mut pc = Console::new();
    let set = zipped(&[("epr-21576h.ic27".into(), b"rom".to_vec())]);
    let rows = pc.drop(&[
        ("a.bin", &known_ps2()),
        ("sub/b.rom", &ps1()),
        ("c.txt", &prod_keys("a")),
        ("fw", &ds_firmware(256 << 10, 0xFF)),
        ("Naomi.zip", &set),
    ]);
    assert!(rows.iter().all(|row| row.outcome == Outcome::Filed), "{rows:?}");
    assert_eq!(fs::read(pc.placed("pcsx2/bios/ps2-known.bin")).unwrap(), known_ps2());
    assert_eq!(fs::read(pc.placed("duckstation/bios/b.rom")).unwrap(), ps1());
    assert_eq!(fs::read(pc.placed("switch/system/prod.keys")).unwrap(), prod_keys("a"));
    assert!(pc.placed("melonds/firmware.bin").is_file());
    assert_eq!(fs::read(pc.placed("retroarch/system/dc/naomi.zip")).unwrap(), set, "whole, never opened");
    assert_eq!(fs::read(pc.dropped("c.txt")).unwrap(), prod_keys("a"));
    let mut keys = serde_json::to_value(of(&rows, "c.txt")).unwrap();
    // Windows takes both, and shows what each part was written with.
    let slashes = |text: &str| text.replace('\\', "/");
    keys["dest"] = slashes(keys["dest"].as_str().unwrap()).into();
    let dest = slashes(&pc.placed("switch/system/prod.keys").display().to_string());
    let wanted = serde_json::json!({"file": "c.txt", "label": "Switch console keys", "system": "switch",
        "system_label": "The switch", "outcome": "filed", "reason": "", "dest": dest});
    assert_eq!(keys, wanted);
    assert!(pc.look().iter().all(|row| row.outcome == Outcome::Same));
}

#[test]
fn half_an_arcade_set_is_not_filed() {
    let mut pc = Console::new();
    let whole = zipped(&[("epr-21576h.ic27".into(), b"rom".repeat(99))]);
    assert_eq!(pc.drop(&[("naomi.zip", &whole[..whole.len() - 30])])[0].outcome, Outcome::Unknown);
    assert_eq!(pc.drop(&[("naomi.zip", &whole)])[0].outcome, Outcome::Filed);
}

#[test]
fn a_file_waits_for_its_console_and_an_old_tile_counts() {
    let mut pc = Console::new();
    pc.grid.live = ["pcsx2".to_owned()].into();
    let row = pc.drop(&[("k", &prod_keys("a"))]).remove(0);
    assert_eq!((row.outcome, row.system_label.as_deref()), (Outcome::Waiting, Some("The switch")));
    pc.grid.live = ["ryujinx".to_owned()].into();
    assert_eq!(pc.outcome(), Outcome::Filed);
}

// spec 07 R61
#[test]
fn a_different_file_is_kept_until_the_player_says_so() {
    let mut pc = Console::new();
    let target = pc.placed("switch/system/prod.keys");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "mine").unwrap();
    pc.put(&[("k", &prod_keys("a"))]);
    assert_eq!(pc.outcome(), Outcome::Kept);
    assert_eq!(fs::read(&target).unwrap(), b"mine");

    pc.choose("k");
    assert_eq!(pc.outcome(), Outcome::Replaced);
    assert_eq!(fs::read(&target).unwrap(), prod_keys("a"));
    assert_eq!(pc.set_aside(), [b"mine"]);
    // The choice was for once.
    assert!(pc.app().bios.folder.chosen.lock().unwrap().is_empty());
}

// spec 07 R62
#[test]
fn a_verified_dump_replaces_one_that_is_not_never_the_reverse() {
    let mut pc = Console::new();
    let target = pc.placed("pcsx2/bios/ps2-known.bin");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, b"cut").unwrap();
    pc.put(&[("a", &known_ps2())]);
    assert_eq!(pc.outcome(), Outcome::Replaced);
    let other = padded(b"RESET ROMVER", 4 << 20);
    let rows = pc.drop(&[("ps2-known.bin", &other)]);
    assert_eq!(of(&rows, "ps2-known.bin").outcome, Outcome::Kept);
    assert_eq!(fs::read(&target).unwrap(), known_ps2());
}

// spec 07 R63
#[test]
fn a_firmware_melonds_wrote_into_is_still_in_place() {
    let mut pc = Console::new();
    pc.drop(&[("fw", &ds_firmware(256 << 10, 0xFF))]);
    fs::write(pc.placed("melonds/firmware.bin"), b"with the wifi settings").unwrap();
    assert_eq!(pc.outcome(), Outcome::Same);
}

// spec 07 R63
#[test]
fn a_dsi_nand_in_place_offers_no_choice() {
    let mut pc = Console::new();
    let nand = pc.placed("melonds/dsi_nand.bin");
    fs::create_dir_all(nand.parent().unwrap()).unwrap();
    fs::write(&nand, b"saves").unwrap();
    // Takes no room on the disk.
    fs::File::create(pc.dropped("nand.bin")).unwrap().set_len(240 << 20).unwrap();
    pc.choose("nand.bin");
    let row = pc.look().remove(0);
    assert_eq!(row.outcome, Outcome::Unneeded);
    assert!(row.reason.contains("DSiWare"));
    assert_eq!(fs::read(&nand).unwrap(), b"saves");
}

// spec 07 R64
#[test]
fn two_files_of_one_name_replaced_together_are_both_set_aside() {
    let mut pc = Console::new();
    for region in ["USA", "JAP"] {
        let folder = pc.placed("dolphin/User/GC").join(region);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("IPL.bin"), region).unwrap();
    }
    pc.put(&[("IPL.bin", &padded(b"ArtX Inc", 2 << 20))]);
    assert_eq!(pc.outcome(), Outcome::Kept);
    pc.choose("IPL.bin");
    assert_eq!(pc.outcome(), Outcome::Replaced);
    assert_eq!(pc.set_aside(), [b"JAP", b"USA"]);
}

#[test]
fn the_file_the_player_chose_wins_over_another_dropped_one() {
    let mut pc = Console::new();
    let rows = pc.drop(&[("a", &prod_keys("a")), ("b", &prod_keys("c"))]);
    assert_eq!((rows[0].outcome, rows[1].outcome), (Outcome::Filed, Outcome::Kept));
    pc.choose("b");
    pc.look();
    assert_eq!(fs::read(pc.placed("switch/system/prod.keys")).unwrap(), prod_keys("c"));
    let rows = pc.look();
    assert_eq!((of(&rows, "a").outcome, of(&rows, "b").outcome), (Outcome::Kept, Outcome::Same));
}

#[test]
fn a_place_that_cannot_be_written_fails_and_is_tried_again() {
    let mut pc = Console::new();
    fs::create_dir_all(pc.placed("switch")).unwrap();
    fs::write(pc.placed("switch/system"), b"in the way").unwrap();
    pc.put(&[("k", &prod_keys("a"))]);
    assert_eq!(pc.outcome(), Outcome::Failed);
    fs::remove_file(pc.placed("switch/system")).unwrap();
    assert_eq!(pc.outcome(), Outcome::Filed);
}

// spec 07 R68
#[test]
fn nothing_is_written_through_a_link_nor_outside_our_folders() {
    let mut pc = Console::new();
    let elsewhere = pc.server.folder.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(pc.placed("switch/system")).unwrap();
    // Where the file goes.
    platform::files::link_dir(&pc.placed("switch/system/prod.keys"), &elsewhere).unwrap();
    // The folder of the pack leads out of the player's.
    fs::create_dir_all(pc.placed("duckstation")).unwrap();
    platform::files::link_dir(&pc.placed("duckstation/bios"), &elsewhere).unwrap();
    // A folder between the two does.
    fs::create_dir_all(pc.placed("retroarch/system")).unwrap();
    platform::files::link_dir(&pc.placed("retroarch/system/dc"), &elsewhere).unwrap();
    let set = zipped(&[("a".into(), b"rom".to_vec())]);
    let rows = pc.drop(&[("k", &prod_keys("a")), ("b.rom", &ps1()), ("naomi.zip", &set)]);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.outcome == Outcome::Failed), "{rows:?}");
    assert!(of(&rows, "k").reason.ends_with("is a link or a folder."));
    assert!(of(&rows, "b.rom").reason.ends_with("is outside the folders GameCore writes in."));
    assert!(of(&rows, "naomi.zip").reason.contains("leads outside"));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

// ── firmwares ──

fn borrowed(files: &[(String, Vec<u8>)]) -> Vec<(&str, &[u8])> {
    files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect()
}

// spec 07 R69
#[test]
fn two_dropped_firmwares_are_never_mixed_and_a_few_pieces_are_none() {
    let mut pc = Console::new();
    let folders: Vec<_> =
        pieces(40, "c").into_iter().map(|(name, bytes)| (format!("fw/{name}/00"), bytes)).collect();
    pc.put(&borrowed(&folders));
    let rows = pc.drop(&[
        ("a.zip", &zipped(&pieces(40, "a"))),
        ("b.ZIP", &zipped(&pieces(50, "b"))),
        ("few.zip", &zipped(&pieces(3, "d"))),
    ]);
    let seen: Vec<_> = rows.iter().map(|row| (row.file.as_str(), row.outcome)).collect();
    assert_eq!(
        seen,
        [
            ("a.zip", Outcome::Filed),
            ("b.ZIP", Outcome::Filed),
            ("few.zip", Outcome::Unknown),
            ("fw", Outcome::Filed)
        ]
    );
    assert_eq!(of(&rows, "few.zip").reason, "3 .nca files: too few for a Switch firmware.");
    let asked = |count| ("switch".to_owned(), count, false);
    assert_eq!(*pc.installs.lock().unwrap(), [asked(40), asked(50), asked(40)]);
}

#[test]
fn the_firmware_the_player_chose_goes_first() {
    let mut pc = Console::new();
    pc.put(&[("a.zip", &zipped(&pieces(40, "a"))), ("b.zip", &zipped(&pieces(50, "b")))]);
    pc.choose("b.zip");
    pc.look();
    let calls = pc.installs.lock().unwrap().clone();
    assert_eq!(calls, [("switch".to_owned(), 50, true), ("switch".to_owned(), 40, false)]);
}

#[test]
fn without_a_pack_that_installs_it_a_firmware_says_so() {
    let mut pc = Console::new();
    pc.watcher.install = crate::bios::watch::Watcher::default().install;
    let row = pc.drop(&[("PS3UPDAT.PUP", b"SCEUF....")]).remove(0);
    assert_eq!((row.outcome, row.system.as_deref()), (Outcome::Failed, Some("rpcs3")));
    assert_eq!(row.reason, "This console's pack cannot install a firmware.");
}
