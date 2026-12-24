use std::time::{Duration, Instant};

use super::*;
use crate::bios::testing::{ds_firmware, padded};

fn hit(name: &str, content: &[u8]) -> Option<Hit> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("file");
    fs::write(&path, content).unwrap();
    Table::shipped().identify(name, &path).unwrap()
}

fn target(name: &str, content: &[u8]) -> String {
    hit(name, content).map_or("nothing".into(), |hit| format!("{}: {}", hit.system, hit.names.join(" ")))
}

#[test]
fn the_shipped_table_is_whole() {
    let table = Table::shipped();
    assert_eq!(table.known.len(), 124);
    // Both American dumps of the Mega-CD.
    for md5 in ["2efd74e3232ff260e371b99f84024f7f", "854b9150240a198070150e4566ae1290"] {
        assert_eq!(table.known[md5].names, ["bios_CD_U.bin"]);
    }
}

#[test]
fn text_files_are_told_by_their_lines() {
    let hex = "0123456789abcdef".repeat(2);
    assert_eq!(target("x", format!("\u{feff}\tmaster_key_0a = {hex}\r\n").as_bytes()), "switch: prod.keys");
    assert_eq!(target("x", format!("{hex} = {hex}\n\n{hex}={hex}").as_bytes()), "switch: title.keys");
    assert_eq!(target("keys.txt", format!("# mine\n{hex} # a game\n{hex}\n").as_bytes()), "cemu: keys.txt");
    // Any hash and the key of a PS3 disc look like one.
    assert_eq!(target("game.dkey", hex.as_bytes()), "nothing");
    assert_eq!(target("keys.txt", b"# nothing here\n"), "nothing");
    assert_eq!(target("x", format!("other_key = {hex}").as_bytes()), "nothing");
    assert_eq!(target("x", b"master_key_00 = cut"), "nothing");
    let azahar = hit("aes_keys.txt", b"slot0x2CKeyX=00").unwrap();
    assert!(matches!(azahar.kind, Kind::Unneeded(why) if why.contains("decrypted")));
}

// spec 07 R66
#[test]
fn a_text_of_empty_lines_does_not_hold_the_look() {
    let began = Instant::now();
    assert_eq!(by_text("keys.txt", &format!("{}x", "\n".repeat(1 << 20))), None);
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn images_are_told_by_content_name_and_size() {
    let of = |size: usize| vec![1; size];
    let cases = [
        ("a/IPL.bin", padded(b"PAL  ArtX Inc", 2 << 20), "gamecube: GC/EUR/IPL.bin"),
        ("USA/ipl.rom", of(2 << 20), "gamecube: GC/USA/IPL.bin"),
        ("x.bin", padded(b"ArtX Inc", 2 << 20), "gamecube: GC/USA/IPL.bin GC/JAP/IPL.bin"),
        ("dsp_rom.bin", of(8192), "gamecube: GC/dsp_rom.bin"),
        ("BIOS7.bin", of(16 << 10), "melonds: bios7.bin"),
        ("bios9.bin", of(4 << 10), "melonds: bios9.bin"),
        ("bios9.bin", of(16 << 10), "nothing"),
        ("biosdsi7.bin", of(64 << 10), "melonds: dsi_bios7.bin"),
        ("firmware.bin", of(512 << 10), "melonds: firmware.bin"),
        ("any", ds_firmware(256 << 10, 0xFF), "melonds: firmware.bin"),
        ("any", ds_firmware(256 << 10, DSI_CONSOLE), "melonds: dsi_firmware.bin"),
        ("any", ds_firmware(128 << 10, 0xFF), "melonds: dsi_firmware.bin"),
        ("gba.bin", of(16 << 10), "gba: gba_bios.bin"),
        ("sgb.bin", of(256), "gb: sgb_bios.bin"),
        ("dmg_boot.bin", of(256), "gb: gb_bios.bin"),
        ("cgb_boot.bin", of(2304), "gbc: gbc_bios.bin"),
        ("whatever.bin", of(256), "nothing"),
    ];
    for (name, content, wanted) in cases {
        assert_eq!(target(name, &content), wanted, "{name}");
    }
    assert!(hit("any", &ds_firmware(128 << 10, 0)).unwrap().note.contains("no DS menu"));
    assert_eq!(hit("x", b"SCEUF...").unwrap().kind, Kind::Pup);
    assert!(matches!(hit("x.sprx", b"\x4f\x15\x3d\x1d..").unwrap().kind, Kind::Unneeded(_)));
}

#[test]
fn a_piece_of_a_switch_firmware_is_told_by_its_name() {
    let id = "0123456789ABCDEF0123456789abcdef";
    for name in [format!("{id}.nca"), format!("a/{id}.cnmt.nca"), format!("a.zip/{id}.NCA/00")] {
        assert_eq!(nca_id(&name), Some(id.to_lowercase()), "{name}");
    }
    assert_eq!(nca_id("game.nca"), None);
    assert_eq!(nca_id(&format!("{id}.nca/01")), None);
}

#[test]
fn litter_is_silent() {
    for name in ["README.txt", "a/Thumbs.db", "__MACOSX/x.bin", "a/._x.bin", ".DS_Store", "desktop.ini"] {
        assert!(is_junk(name), "{name}");
    }
    assert!(!is_junk("a.txt/x.bin"));
}
