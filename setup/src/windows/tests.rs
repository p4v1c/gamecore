//! What the tests of this folder share, and what they check of the whole.
//!
//! They run on Windows. None of them changes the PC.

use std::{fs, path::Path, sync::Arc};

use super::Windows;
use crate::{
    conf,
    record::Record,
    settings::{Facts, Mode, Settings},
    steps::common,
    system::{Step, SystemSetup},
};

fn facts() -> Facts {
    Facts {
        os: platform::Os::Windows,
        player: Some("player".into()),
        root: r"C:\Program Files\GameCore".into(),
        data: r"C:\Users\player\Documents\GameCore".into(),
    }
}

/// A full console, as somebody gets it who answers nothing.
pub fn settings() -> Settings {
    let nothing = Record::open(Path::new(r"C:\there\is\no\such\folder")).unwrap();
    Settings::resolve(&conf::Values::new(), &nothing, &facts()).unwrap().0
}

pub fn record_of(folder: &Path, text: &str) -> Record {
    fs::write(folder.join("install-manifest.json"), text).unwrap();
    Record::open(folder).unwrap()
}

fn steps() -> Vec<Box<dyn Step>> {
    let system: Arc<dyn SystemSetup> = Arc::new(Windows);
    system.steps(common(&system, None))
}

/// As `install.ps1` writes it: what an install of the Python edition leaves.
const FORMER: &str = r#"{
  "settings": {"ConsoleUser": "player", "CodeRoot": "C:\\Program Files\\GameCore", "DataRoot": "D:\\Games",
    "Port": 8765, "WebPort": 9443, "ConsoleMode": "1", "Mode": "full", "Autologon": "1", "Ssh": "0",
    "Kiosk": "1", "QuietBoot": "0", "DefenderOff": "0", "EMULATORS": "all", "APPS": "none"},
  "configure-boot-visuals": {"bootuxdisabled": null}
}"#;

#[test]
fn a_pc_of_the_python_edition_keeps_its_choices_and_is_undone_by_the_same_names() {
    let folder = tempfile::tempdir().unwrap();
    let record = record_of(folder.path(), FORMER);
    let facts = Facts { data: "C:\\elsewhere".into(), player: None, ..facts() };
    let (kept, _) = Settings::resolve(&conf::Values::new(), &record, &facts).unwrap();
    assert_eq!((kept.player.as_str(), kept.data.as_path()), ("player", Path::new(r"D:\Games")));
    assert_eq!((kept.port, kept.lan_port, kept.mode), (8765, 9443, Mode::Console));
    assert_eq!([kept.ssh, kept.kiosk, kept.quiet_boot, kept.defender_off], [false, true, false, false]);

    let own: Vec<_> = steps().iter().map(|step| step.name()).collect();
    for name in [
        "register-installed-app",
        "turn-off-defender",
        "create-data-root",
        "write-session-env",
        "install-caddy",
        "configure-firewall",
        "install-openssh",
        "configure-power",
        "allow-bluetooth-wake",
        "set-wifi-location",
        "configure-autologon",
        "set-user-profile",
        "register-session-task",
        "set-kiosk-shell",
        "configure-boot-visuals",
        "install-curtain",
        "enable-device-lockdown",
    ] {
        assert_eq!(own.iter().filter(|own| **own == name).count(), 1, "{name}");
    }
}

#[test]
fn what_takes_the_place_of_the_desktop_comes_after_what_it_needs() {
    let steps = steps();
    let at = |name: &str| steps.iter().position(|step| step.name() == name).unwrap();
    assert!(
        at("configure-autologon") < at("install-curtain") && at("set-kiosk-shell") < at("install-curtain")
    );
    assert!(at("register-session-task") < at("set-kiosk-shell"));
    assert!(at("turn-off-defender") < at(crate::steps::PROGRAM_FILES));
    for step in steps.iter().filter(|step| step.replaces_the_desktop()) {
        assert!(step.is_console_only(), "{}", step.name());
    }
}
