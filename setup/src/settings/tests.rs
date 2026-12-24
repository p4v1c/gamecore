use std::fs;

use super::*;
use crate::conf;

fn facts(os: Os) -> Facts {
    let (root, data) = match os {
        Os::Linux => ("/opt/GameCore", "/userdata"),
        Os::Windows => (r"C:\Program Files\GameCore", r"C:\Users\player\Documents\GameCore"),
    };
    Facts { os, player: Some("player".into()), root: root.into(), data: data.into() }
}

fn no_record() -> Record {
    Record::open(Path::new("/there/is/no/such/folder")).unwrap()
}

fn resolve(os: Os, text: &str) -> Result<(Settings, Vec<String>)> {
    Settings::resolve(&conf::parse(text).unwrap(), &no_record(), &facts(os))
}

fn refusal(os: Os, text: &str) -> String {
    resolve(os, text).unwrap_err().to_string()
}

#[test]
fn nothing_said_is_a_full_console() {
    let (settings, warnings) = resolve(Os::Linux, "").unwrap();
    assert!(warnings.is_empty());
    assert_eq!((settings.mode, settings.port, settings.lan_port), (Mode::Console, 8765, 8443));
    assert_eq!((settings.emulators, settings.addons.text()), (Choice::All, "rom-manager".to_owned()));
    assert_eq!((settings.trusts_network, settings.ssh), (None, true));
}

#[test]
fn each_wrong_value_is_refused_by_its_name() {
    for (os, text, says) in [
        (Os::Linux, "USER_NAME='a b'", "USER_NAME 'a b'"),
        (Os::Windows, "USER_NAME='a\"b'", "USER_NAME"),
        (Os::Linux, "GAMECORE_PATH=opt", "GAMECORE_PATH must be a full path"),
        (Os::Linux, "GAMECORE_PATH=/", "the whole system"),
        (Os::Linux, "GAMECORE_PATH=/opt/a/", "must not end with /"),
        (Os::Linux, "GAMECORE_DATA='/my games'", "a systemd unit cannot carry"),
        (Os::Linux, "GAMECORE_DATA=/srv/../etc", "must not hold . or .."),
        (Os::Windows, r"GAMECORE_PATH=D:\", "the whole drive"),
        (Os::Windows, r"GAMECORE_DATA=\\server\share\x", "must be a full path"),
        (Os::Linux, "BIOS_SOURCE=bios", "BIOS_SOURCE must be a full path"),
        (Os::Linux, "WEB_PORT=0", "WEB_PORT must be a port number"),
        (Os::Linux, "WEB_PORT=+80", "WEB_PORT must be a port number"),
        (Os::Windows, "LAN_PORT=65536", "LAN_PORT must be a port number"),
        (Os::Linux, "LAN_PORT=8765", "cannot share a port"),
        (Os::Linux, "CONSOLE_MODE=yes", "CONSOLE_MODE must be 1 or 0"),
        (Os::Linux, "MODE=big", "MODE must be full or minimal"),
        (Os::Linux, "EMULATORS='nes ../x'", "EMULATORS holds '../x'"),
    ] {
        assert!(refusal(os, text).contains(says), "{text}: {}", refusal(os, text));
    }
}

// spec 11 R11
#[test]
fn a_key_with_a_line_break_is_refused() {
    let given = Values::from([("SS_PASSWORD".to_owned(), "a\nGAMECORE_PATH=/evil".to_owned())]);
    let refused = Settings::resolve(&given, &no_record(), &facts(Os::Linux)).unwrap_err();
    assert!(refused.to_string().contains("SS_PASSWORD holds a line break"));
}

// spec 11 R12
#[test]
fn an_unknown_key_is_a_warning() {
    let (settings, warnings) = resolve(Os::Linux, "EMULATOR=nes").unwrap();
    assert_eq!(settings.emulators, Choice::All);
    assert!(matches!(warnings.as_slice(), [one] if one.starts_with("EMULATOR is not a setting")));
}

// spec 11 R13
#[test]
fn minimal_or_an_empty_list_means_none() {
    let (settings, _) = resolve(Os::Linux, "MODE=minimal\nEMULATORS=nes\nAPPS=all").unwrap();
    assert!(settings.emulators.is_none() && settings.apps.is_none());
    for text in ["EMULATORS=", "EMULATORS=none", "EMULATORS=''"] {
        assert!(resolve(Os::Windows, text).unwrap().0.emulators.is_none(), "{text}");
    }
    let (some, _) = resolve(Os::Windows, "EMULATORS='NES  ppsspp'").unwrap();
    assert_eq!(some.emulators.text(), "nes ppsspp");
}

// spec 11 R14
#[test]
fn the_data_may_not_be_inside_the_program_nor_the_program_inside_the_data() {
    for (os, text) in [
        (Os::Linux, "GAMECORE_DATA=/opt/GameCore"),
        (Os::Linux, "GAMECORE_DATA=/opt/GameCore/data"),
        (Os::Windows, r"GAMECORE_DATA='c:\program files\GAMECORE\Games'"),
        (Os::Linux, "GAMECORE_PATH=/userdata/program"),
    ] {
        assert!(refusal(os, text).contains("choose another folder"), "{text}");
    }
    assert!(resolve(Os::Linux, "GAMECORE_DATA=/opt/GameCore2").is_ok());
}

// spec 11 R15
#[test]
fn the_documents_of_onedrive_are_not_the_default() {
    let of = |documents| data_root_of_a_new_install(documents, r"C:\Users\p");
    assert_eq!(of(r"C:\Users\p\Documents"), r"C:\Users\p\Documents\GameCore");
    assert_eq!(of(r"C:\Users\p\OneDrive\Documents"), r"C:\Users\p\GameCore");
    assert_eq!(of(r"C:\Users\p\OneDrive - A Company\Documents"), r"C:\Users\p\GameCore");
    assert_eq!(of(r"D:\OneDriveless"), r"D:\OneDriveless\GameCore");
}

// spec 11 R16
#[test]
fn the_player_is_who_sits_at_the_pc_unless_somebody_says_otherwise() {
    assert_eq!(resolve(Os::Windows, "").unwrap().0.player, "player");
    assert_eq!(resolve(Os::Windows, "USER_NAME='Living Room'").unwrap().0.player, "Living Room");
    let nobody = Facts { player: None, ..facts(Os::Linux) };
    let refused = Settings::resolve(&Values::new(), &no_record(), &nobody).unwrap_err();
    assert!(refused.to_string().contains("USER_NAME is missing"));
}

// spec 11 R17, R18
#[test]
fn a_second_run_starts_from_the_last_choices_and_does_not_move_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("program");
    fs::create_dir(&program).unwrap();
    fs::write(program.join("VERSION"), "v1.0.0\n").unwrap();
    let mut record = Record::open(folder.path()).unwrap();
    let facts = Facts { root: program.clone(), ..facts(Os::Linux) };
    let first = conf::parse("CONSOLE_MODE=0\nEMULATORS=nes\nADDONS=\nWEB_PORT=9000\nSS_USER=me").unwrap();
    let (settings, _) = Settings::resolve(&first, &record, &facts).unwrap();
    record.set_settings(settings.to_keep()).unwrap();
    assert!(!fs::read_to_string(folder.path().join("install-manifest.json")).unwrap().contains("me\""));

    let (again, _) = Settings::resolve(&conf::parse("WEB_PORT=9001").unwrap(), &record, &facts).unwrap();
    assert_eq!((again.mode, again.port, again.root.clone()), (Mode::Application, 9001, program));
    assert_eq!((again.emulators.text(), again.addons.text()), ("nes".to_owned(), "none".to_owned()));

    let moved = conf::parse("GAMECORE_PATH=/opt/Other").unwrap();
    let refused = Settings::resolve(&moved, &record, &facts).unwrap_err().to_string();
    assert!(refused.contains("uninstall it first"), "{refused}");
}

#[test]
fn an_old_install_keeps_its_data_in_the_program_folder() {
    let folder = tempfile::tempdir().unwrap();
    let text = "USER_NAME=player\nGAMECORE_PATH=/opt/GameCore\n";
    fs::write(folder.path().join("manifest.env"), text).unwrap();
    let record = Record::open(folder.path()).unwrap();
    let settings = Settings::installed(&record, &facts(Os::Linux)).unwrap().unwrap();
    assert_eq!(settings.data, settings.root);
    assert_eq!(settings.mode, Mode::Console);
    assert!(Settings::installed(&no_record(), &facts(Os::Linux)).unwrap().is_none());
}

// spec 11 R19
#[test]
fn a_password_shows_in_no_debug_print() {
    let (settings, _) = resolve(Os::Linux, "WEB_PASSWORD=hunter2\nSS_PASSWORD=hunter3").unwrap();
    assert!(!format!("{settings:?}").contains("hunter"));
    assert!(!format!("{:?}", settings.to_keep()).contains("hunter"));
}
