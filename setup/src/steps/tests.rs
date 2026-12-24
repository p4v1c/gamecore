use std::{cell::RefCell, fs, path::Path};

use platform::Os;

use super::*;
use crate::{conf, fake::FakeSystem, record::Record, secret::Secret, system::Step};

struct Pc {
    _folder: tempfile::TempDir,
    fake: Arc<FakeSystem>,
    system: Arc<dyn SystemSetup>,
    record: Record,
}

fn pc() -> Pc {
    let folder = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeSystem::new(folder.path(), Os::Linux));
    fs::create_dir_all(fake.state_dir()).unwrap();
    fs::create_dir_all(fake.data()).unwrap();
    let record = Record::open(&fake.state_dir()).unwrap();
    Pc { _folder: folder, system: fake.clone(), fake, record }
}

impl Pc {
    fn settings(&self, conf: &str) -> Settings {
        Settings::resolve(&conf::parse(conf).unwrap(), &self.record, &self.fake.facts()).unwrap().0
    }

    /// What was said, and how it ended.
    fn apply(&mut self, step: &dyn Step, settings: &Settings) -> (String, Result<()>) {
        let said = RefCell::new(String::new());
        let done =
            step.apply(settings, &mut self.record, &|line| *said.borrow_mut() += &format!("{line:?}\n"));
        (said.into_inner(), done)
    }

    fn write(&self, name: &str, content: &str) {
        let path = self.fake.data().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

// On a new PC the server has never run: the password and the tiles were lost, for want of a folder.
#[test]
fn the_folder_of_the_settings_is_there_before_the_steps_that_write_in_it() {
    let mut pc = pc();
    fs::remove_dir(pc.fake.data()).unwrap();
    let settings = pc.settings("");
    let step = common(&pc.system, None).data_folder;
    let config = pc.fake.data().join("config");
    for given in [pc.fake.data(), config.clone()] {
        assert_eq!(step.plan(&settings, &pc.record).unwrap().len(), 1);
        pc.apply(&*step, &settings).1.unwrap();
        assert!(config.is_dir() && step.plan(&settings, &pc.record).unwrap().is_empty());
        assert_eq!(pc.fake.asked(), [format!("give {}", given.display())]);
        // The data of a PC where only the folder was made.
        fs::remove_dir(&config).unwrap();
    }
}

#[test]
fn a_folder_of_another_account_is_given_back_to_the_player() {
    let mut pc = pc();
    let settings = pc.settings("");
    let step = common(&pc.system, None).data_folder;
    pc.write("config/apps.json", "{}");
    pc.write("emu/nes/a.nes", "a game");
    assert!(step.plan(&settings, &pc.record).unwrap().is_empty());
    let emu = pc.fake.data().join("emu");
    pc.fake.behave(|behaviour| behaviour.of_another = vec![emu.clone()]);
    assert_eq!(step.plan(&settings, &pc.record).unwrap(), [format!("give {} to player", emu.display())]);
    pc.apply(&*step, &settings).1.unwrap();
    assert_eq!(pc.fake.asked(), [format!("give {}", emu.display())]);
}

// spec 11 R32
#[test]
fn the_web_password_there_is_stays_unless_one_is_typed_today() {
    let mut pc = pc();
    let step = common(&pc.system, None).web_password;
    let conf = pc.settings("WEB_PASSWORD=of-the-file");
    assert_eq!(step.plan(&conf, &pc.record).unwrap().len(), 1);
    pc.apply(&*step, &conf).1.unwrap();
    let asked = pc.fake.asked();
    assert!(asked.iter().any(|line| line.ends_with("bin/gamecore auth-reset")), "{asked:?}");
    pc.write("config/auth.json", "{}");
    assert!(step.plan(&conf, &pc.record).unwrap().is_empty());
    let typed =
        Settings { web_password: Some(Secret::new("typed")), web_password_is_new: true, ..pc.settings("") };
    assert_eq!(step.plan(&typed, &pc.record).unwrap().len(), 1);
    assert!(step.plan(&pc.settings(""), &pc.record).unwrap().is_empty());
}

#[test]
fn a_web_page_without_a_password_is_said() {
    let mut pc = pc();
    let step = common(&pc.system, None).web_password;
    let settings = pc.settings("");
    assert!(step.plan(&settings, &pc.record).unwrap()[0].contains("no password was given"));
    assert!(pc.apply(&*step, &settings).0.contains("stays locked"));
}

// spec 11 R26
#[test]
fn the_index_is_built_once_and_an_empty_one_is_noticed() {
    let mut pc = pc();
    let step = common(&pc.system, None).media_index;
    let settings = pc.settings("");
    assert!(!step.is_core());
    assert!(step.plan(&pc.settings("MEDIA_INDEX=0"), &pc.record).unwrap().is_empty());
    assert_eq!(step.plan(&settings, &pc.record).unwrap().len(), 1);
    // The fake program answers that all is well, and writes nothing.
    assert!(pc.apply(&*step, &settings).1.unwrap_err().to_string().contains("nothing was written"));
    pc.fake.behave(|behaviour| behaviour.failing.push("build-media-index".into()));
    assert!(pc.apply(&*step, &settings).1.unwrap_err().to_string().contains("later by itself"));
    pc.write("emu/gamescrape/launchbox.sqlite", "");
    assert_eq!(step.plan(&settings, &pc.record).unwrap().len(), 1);
    pc.write("emu/gamescrape/launchbox.sqlite", "rows");
    assert!(step.plan(&settings, &pc.record).unwrap().is_empty());
}

const LIST: &str = r#"[{"id": "nes", "kind": "emulator", "label": "NES", "offered": true, "removed": true},
 {"id": "ps2", "kind": "emulator", "label": "PlayStation 2"},
 {"id": "xbox", "kind": "emulator", "label": "Xbox", "offered": false},
 {"id": "steam", "kind": "app", "label": "Steam", "offered": true}]"#;

// spec 11 R47, R97
#[test]
fn an_emulator_removed_since_stays_away_and_a_failure_is_one_warning() {
    let mut pc = pc();
    let step = common(&pc.system, None).emulators;
    let settings = pc.settings("");
    let install = "[gamecore-emu] installing NES (1/2)\n[gamecore-emu] FAILED nes: no network\n\
                   [gamecore-emu] installing PlayStation 2 (2/2)\n[gamecore-emu] FAILED ps2: no network";
    pc.fake.behave(|behaviour| {
        behaviour.answers = vec![("emu list".into(), LIST.into()), ("emu install".into(), install.into())];
    });
    let failed = pc.apply(&*step, &settings).1.unwrap_err().to_string();
    assert!(failed.starts_with("NES, PlayStation 2: no network. Try again"), "{failed}");
    let asked = |pc: &Pc| pc.fake.asked().into_iter().find(|line| line.contains("emu install")).unwrap();
    // The first time, what was chosen is installed, whatever another edition removed.
    assert!(asked(&pc).ends_with("emu install nes ps2 steam"));

    pc.fake.behave(|behaviour| behaviour.answers.truncate(1));
    let (said, done) = pc.apply(&*step, &settings);
    done.unwrap();
    assert!(said.contains("NES was removed since"));
    assert!(asked(&pc).ends_with("emu install ps2 steam"));
    // Asked for by its name, it comes back; one nobody has is a warning.
    let (said, done) = pc.apply(&*step, &pc.settings("EMULATORS='nes xbox'\nAPPS=none"));
    done.unwrap();
    assert!(said.contains("GameCore has no 'xbox'"));
    assert!(asked(&pc).ends_with("emu install nes"));
}

// spec 11 R97
#[test]
fn nothing_is_asked_when_nothing_is_wanted() {
    let pc = pc();
    let steps = common(&pc.system, None);
    let settings = pc.settings("MODE=minimal\nADDONS=none\nMEDIA_INDEX=0");
    for step in [steps.emulators, steps.addons, steps.media_index, steps.bios_folder, steps.program_files] {
        assert!(step.plan(&settings, &pc.record).unwrap().is_empty(), "{}", step.name());
    }
    assert!(pc.fake.asked().is_empty());
}

#[test]
fn only_the_addons_that_are_missing_are_installed_and_each_is_removed_at_the_end() {
    let mut pc = pc();
    let step = common(&pc.system, None).addons;
    let settings = pc.settings("ADDONS='rom-manager bios-manager'");
    pc.record.set_settings(settings.to_keep()).unwrap();
    pc.write("config/addons.json", r#"{"rom-manager": {}, "../evil": {}}"#);
    pc.fake.behave(|behaviour| behaviour.failing.push("bios-manager".into()));
    let failed = format!("{:#}", pc.apply(&*step, &settings).1.unwrap_err());
    assert!(failed.contains("bios-manager: ") && !failed.contains("rom-manager"), "{failed}");
    assert!(step.is_recorded(&pc.record));
    pc.fake.asked();
    step.undo(&pc.record, &|_| {}).unwrap();
    let asked = pc.fake.asked();
    assert!(
        matches!(asked.as_slice(), [services, one]
            if services == "open the services of player" && one.ends_with("gamecore-setup addon remove rom-manager")),
        "{asked:?}"
    );
}

// spec 11 R22
#[test]
fn a_copy_that_fails_is_fatal_and_names_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let from = folder.path().join("from");
    fs::create_dir_all(from.join("a")).unwrap();
    fs::write(from.join("a/b"), "x").unwrap();
    let to = folder.path().join("to");
    fs::create_dir_all(to.join("a/b")).unwrap();
    assert!(copy_tree(&from, &to).unwrap_err().to_string().contains("b -> "));
    assert!(copy_tree(Path::new("/no/such/release"), &to).is_err());
}

// spec 11 R47
#[test]
#[cfg_attr(windows, ignore = "`/x` is a full path on Linux only")]
fn the_choice_noted_by_the_python_edition_for_windows_counts_too() {
    let mut pc = pc();
    let record = r#"{"settings": {"CodeRoot": "/x", "EMULATORS": "all", "APPS": "all"},
        "install-emulators": {"Asked": "all|all"}}"#;
    fs::write(pc.fake.state_dir().join("install-manifest.json"), record).unwrap();
    pc.record = Record::open(&pc.fake.state_dir()).unwrap();
    pc.fake.behave(|behaviour| behaviour.answers = vec![("emu list".into(), LIST.into())]);
    let step = common(&pc.system, None).emulators;
    let settings = pc.settings("");
    pc.apply(&*step, &settings).1.unwrap();
    assert!(pc.fake.asked().last().unwrap().ends_with("emu install ps2 steam"));
}
