//! The real steps through the real engine, on a PC in a folder that remembers which services are on. One step
//! by itself says nothing of what the others take from it.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use platform::{Answer, Os};
use tempfile::TempDir;

use super::{
    pc::Pc,
    root_programs::tests::put_release,
    session::autologin::{self, tests::put},
    testing::quiet,
};
use crate::{
    conf::Values,
    engine::{self, Outcome, Request},
    fake::FakeSystem,
    record::Record,
    secret::Secret,
    settings::{Facts, Mode, Settings},
    steps::Common,
    system::{Also, Step, SystemSetup},
};

#[derive(Clone)]
struct WholePc {
    fake: Arc<FakeSystem>,
    folder: PathBuf,
    /// The services that are on, now and at every start.
    on: Arc<Mutex<BTreeSet<String>>>,
}

impl WholePc {
    fn is_on(&self, unit: &str) -> bool {
        self.on.lock().unwrap().contains(unit)
    }

    /// `None`: another question.
    fn systemctl(&self, line: &str) -> Option<bool> {
        let words = line.strip_prefix("/usr/bin/systemctl ")?.split(' ');
        let words: Vec<_> = words.filter(|word| !word.starts_with("--") || *word == "--user").collect();
        let (verb, units) = words.split_first()?;
        let units = units.iter().map(|unit| (*unit).to_owned());
        let mut on = self.on.lock().unwrap();
        match *verb {
            "is-enabled" | "is-active" => return Some(units.into_iter().all(|unit| on.contains(&unit))),
            "enable" => on.extend(units),
            "disable" => on.retain(|unit| !units.clone().any(|gone| gone == *unit)),
            _ => return None,
        }
        Some(true)
    }
}

impl SystemSetup for WholePc {
    fn facts(&self) -> Facts {
        self.fake.facts()
    }
    fn check_system(&self) -> Result<()> {
        Ok(())
    }
    fn state_dir(&self) -> PathBuf {
        self.fake.state_dir()
    }
    fn prepare_state_dir(&self) -> Result<()> {
        self.fake.prepare_state_dir()
    }
    fn protect(&self, folder: &Path) -> Result<()> {
        self.fake.protect(folder)
    }
    fn steps(&self, common: Common) -> Vec<Box<dyn Step>> {
        let system = Arc::new(self.clone());
        super::steps(&Pc::at(system, &self.folder.join("system")), common)
    }
    fn is_open(&self) -> bool {
        false
    }
    fn stop_all(&self, _root: &Path) -> Result<()> {
        Ok(())
    }
    fn start_all(&self, _root: &Path) -> Result<()> {
        Ok(())
    }
    fn interface_is_shown(&self) -> Option<bool> {
        None
    }
    fn refresh(&self, _root: &Path) -> Result<()> {
        Ok(())
    }
    fn guard(&self, _is_on: bool) -> Result<()> {
        Ok(())
    }
    fn hand_over(&self, _archive: &Path) -> Result<()> {
        Ok(())
    }
    fn download_dir(&self) -> PathBuf {
        self.fake.download_dir()
    }
    fn as_player(&self, _settings: &Settings, command: Command) -> Command {
        command
    }
    fn check_account(&self, settings: &Settings) -> Result<()> {
        self.fake.check_account(settings)
    }
    fn give_to_player(&self, settings: &Settings, folder: &Path) -> Result<()> {
        self.fake.give_to_player(settings, folder)
    }
    fn addon_python(&self, _data: &Path, _refresh: bool) -> Result<Option<PathBuf>> {
        Ok(None)
    }
    fn addon_was_installed(&self, _data: &Path) -> Result<()> {
        Ok(())
    }
    fn is_administrator(&self) -> bool {
        true
    }
    fn open_wizard(&self, _release: &Path, _address: &str) -> Result<()> {
        Ok(())
    }
    fn check_logon_password(&self, _player: &str, _password: &Secret) -> Option<bool> {
        None
    }
    fn restart_pc(&self) -> Result<()> {
        Ok(())
    }
    fn run(&self, command: &mut Command, limit: Duration, on_line: &mut dyn FnMut(&str)) -> Result<Answer> {
        let words = [command.get_program()].into_iter().chain(command.get_args());
        let line = words.map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        let answer = self.fake.run(command, limit, on_line)?;
        Ok(match self.systemctl(&line) {
            Some(is_so) => Answer { code: Some(i32::from(!is_so)), ..answer },
            None => answer,
        })
    }
}

struct Trial {
    _folder: TempDir,
    pc: Pc,
    whole: WholePc,
    system: Arc<dyn SystemSetup>,
}

const CADDYFILE: &str = "/etc/caddy/Caddyfile";
const KDE: &str = "/etc/sddm.conf.d/kde_settings.conf";
const KDE_BEFORE: &str = "[Autologin]\nUser=owner\nSession=plasma\n";
const ALL: Also = Also { emulators: true, packages: true, user: true };

impl Trial {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let fake = Arc::new(FakeSystem::new(folder.path(), Os::Linux));
        fs::create_dir_all(fake.state_dir()).unwrap();
        put_release(&fake.root());
        let pc = Pc::at(fake.clone(), &folder.path().join("system"));
        for path in [
            "/usr/bin/kwin_x11",
            "/usr/bin/cpupower",
            "/usr/share/wayland-sessions/plasma.desktop",
            "/etc/ca-certificates/trust-source/anchors/other.crt",
            "/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor",
        ] {
            put(&pc, path, "");
        }
        put(&pc, "/etc/nsswitch.conf", "hosts: files dns\n");
        fake.behave(|pc| {
            for (question, answer) in [
                ("getent", "player:x:1000:1001:P:/home/player:/bin/bash"),
                ("passwd -S", "player P"),
                ("pacman -Qq -- caddy", "caddy"),
                ("pacman -Qi", "Required By     : None"),
            ] {
                pc.answers.push((question.into(), answer.into()));
            }
        });
        let whole = WholePc { fake, folder: folder.path().to_owned(), on: Arc::default() };
        Self { system: Arc::new(whole.clone()), _folder: folder, pc, whole }
    }

    /// What the Python edition leaves on a console. Spec 11 §1.3, §1.5, §3.2.
    fn python_console(&self, more: &str) {
        let (fake, state) = (&self.whole.fake, self.system.state_dir());
        let backup = "/var/lib/gamecore/kde_settings.conf.pre-gamecore";
        let manifest = format!(
            "USER_NAME=player\nGAMECORE_PATH={}\nGAMECORE_DATA={}\nWEB_PORT={}\nCONSOLE_MODE=1\nUSER_CREATED=1\n\
             LINGER_ENABLED=1\nINPUT_GROUP_ADDED=1\nSSHD_ENABLED=1\nCPUPOWER_ENABLED=1\nKIOSK_SESSION=gamecore\n\
             KDE_SDDM_BACKUP={backup}\n{more}",
            fake.root().display(),
            fake.data().display(),
            fake.port()
        );
        fs::write(state.join("manifest.env"), manifest).unwrap();
        fs::write(state.join("pacman-installed"), "caddy\n").unwrap();
        put(&self.pc, backup, KDE_BEFORE);
        put(&self.pc, KDE, "[Autologin]\n");
        put(&self.pc, autologin::OURS, "[Autologin]\nUser=player\nSession=gamecore\nRelogin=true\n");
        put(&self.pc, CADDYFILE, "# GameCore\n");
        for path in [
            "/usr/share/xsessions/gamecore.desktop",
            "/usr/local/bin/gamecore-session",
            "/usr/local/bin/gamecore-wake-setup",
            "/etc/sddm.conf.d/zz-gamecore-display.conf",
            "/etc/systemd/system/gamecore-backend.service",
            "/etc/systemd/system/gamecore-wake.service",
            "/etc/systemd/system/gamecore-rearm-console.service",
            "/etc/systemd/system/multi-user.target.wants/gamecore-wake.service",
            "/etc/systemd/logind.conf.d/90-gamecore.conf",
            "/etc/udev/rules.d/99-gamecore-gpu.rules",
            "/etc/udev/rules.d/99-gamecore-input.rules",
            "/etc/udev/rules.d/90-gamecore-wake.rules",
            "/etc/sudoers.d/gamecore-power",
            "/var/lib/caddy/pki/authorities/local/root.key",
            ANCHOR,
        ] {
            put(&self.pc, path, "python");
        }
        for unit in ["caddy.service", "sshd.service", "cpupower.service", "gamecore-backend.service"] {
            self.switch_on(unit);
        }
    }

    fn switch_on(&self, unit: &str) {
        self.whole.on.lock().unwrap().insert(unit.to_owned());
    }

    fn install(&self, mode: &str) -> Outcome {
        let given = Values::from([("CONSOLE_MODE".into(), mode.into())]);
        engine::install(&self.system, Request { given, ..Request::default() }, &quiet).unwrap()
    }

    fn uninstall(&self) {
        assert_eq!(engine::uninstall(&self.system, ALL, false, &quiet).unwrap(), Outcome::Complete);
    }

    /// The files of the system that bear our name, but for the folders this edition always has.
    fn left(&self) -> Vec<String> {
        let system = self.whole.folder.join("system");
        let (mut found, mut todo) = (vec![], vec![system.clone()]);
        while let Some(folder) = todo.pop() {
            for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
                let name = format!("/{}", path.strip_prefix(&system).unwrap().display());
                if path.is_dir() {
                    todo.push(path);
                } else if name.contains("gamecore") {
                    found.push(name);
                }
            }
        }
        found.sort();
        found
    }

    fn has(&self, path: &str) -> bool {
        self.pc.file(path).exists()
    }

    fn nothing_of_a_console_is_left(&self) {
        for path in [
            autologin::OURS,
            "/etc/sddm.conf.d/zz-gamecore-display.conf",
            "/usr/share/xsessions/gamecore.desktop",
            "/etc/systemd/system/gamecore-rearm-console.service",
            "/etc/systemd/system/gamecore-wake.service",
            "/etc/systemd/logind.conf.d/90-gamecore.conf",
            "/etc/udev/rules.d/99-gamecore-gpu.rules",
            "/etc/udev/rules.d/90-gamecore-wake.rules",
            ANCHOR,
        ] {
            assert!(!self.has(path), "{path}");
        }
        assert_eq!(self.pc.text(KDE).unwrap().unwrap(), KDE_BEFORE);
        for unit in ["caddy.service", "sshd.service", "cpupower.service", "gamecore-backend.service"] {
            assert!(!self.whole.is_on(unit), "{unit}");
        }
    }
}

const ANCHOR: &str = "/etc/ca-certificates/trust-source/anchors/Caddy_Local_Authority_1.crt";
const INACTIVE: &str = "CADDY_WAS_ACTIVE=inactive\n";

// spec 11 R67, R68, R69
#[test]
fn a_console_of_the_edition_before_becomes_an_application() {
    for (renews_first, is_cut) in [(false, false), (true, false), (false, true)] {
        let trial = Trial::new();
        trial.python_console(INACTIVE);
        if renews_first {
            trial.install("1");
        }
        if is_cut {
            // The new mode is the first thing that is written.
            let mut record = Record::open(&trial.system.state_dir()).unwrap();
            let mut settings = Settings::installed(&record, &trial.system.facts()).unwrap().unwrap();
            settings.mode = Mode::Application;
            record.set_settings(settings.to_keep()).unwrap();
        }
        trial.install("0");
        trial.nothing_of_a_console_is_left();
        let asked = trial.whole.fake.asked();
        assert!(asked.iter().any(|line| line.ends_with("disable-linger player")));
        // Of the owner from now on: another run takes nothing away again.
        for unit in ["sshd.service", "cpupower.service", "caddy.service"] {
            trial.switch_on(unit);
        }
        put(&trial.pc, ANCHOR, "the owner's");
        put(&trial.pc, KDE, "[Autologin]\nUser=other\n");
        trial.install("0");
        for unit in ["sshd.service", "cpupower.service", "caddy.service"] {
            assert!(trial.whole.is_on(unit), "{unit}, {renews_first}");
        }
        assert!(trial.has(ANCHOR) && trial.pc.text(KDE).unwrap().unwrap().contains("User=other"));
    }
}

// spec 11 R101, R102, R104
#[test]
fn a_console_of_the_edition_before_is_uninstalled_whole() {
    for renews_first in [false, true] {
        let trial = Trial::new();
        trial.python_console(INACTIVE);
        if renews_first {
            trial.install("1");
        }
        trial.whole.fake.asked();
        trial.uninstall();
        trial.nothing_of_a_console_is_left();
        assert_eq!(trial.left(), Vec::<String>::new(), "{renews_first}");
        assert!(!trial.has("/var/lib/caddy/pki") && !trial.has(CADDYFILE));
        let asked = trial.whole.fake.asked();
        for line in ["pacman -Rns --noconfirm -- caddy", "userdel -- player", "gpasswd -d player input"] {
            assert!(asked.iter().any(|asked| asked.ends_with(line)), "{line} in {asked:#?}");
        }
        // It could not leave while its services still ran by themselves.
        let at = |word: &str| asked.iter().position(|line| line.contains(word));
        assert!(at("disable-linger") < at("userdel"));
    }
}

fn of_the_owner(trial: &Trial) {
    let changed = format!("warning: caddy: {CADDYFILE} (Size mismatch)");
    trial.whole.fake.behave(|pc| pc.answers.push(("-Qkk".into(), changed)));
}

// spec 11 R2, R69
#[test]
fn the_site_of_the_owner_is_back_as_soon_as_the_pc_is_no_console() {
    for was_python in [false, true] {
        let trial = Trial::new();
        of_the_owner(&trial);
        if was_python {
            // Its second run wrote "inactive", with the site it had put aside.
            trial.python_console(&format!("{INACTIVE}CADDYFILE_BACKUP={CADDYFILE}.pre-gamecore\n"));
            put(&trial.pc, &format!("{CADDYFILE}.pre-gamecore"), "my.site\n");
        } else {
            put(&trial.pc, CADDYFILE, "my.site\n");
            put(&trial.pc, "/var/lib/caddy/pki/authorities/local/root.key", "the owner's");
            trial.switch_on("caddy.service");
            trial.install("1");
            assert!(trial.pc.text(CADDYFILE).unwrap().unwrap().contains("GameCore"));
        }
        for _ in 0..2 {
            trial.install("0");
            assert_eq!(trial.pc.text(CADDYFILE).unwrap().unwrap(), "my.site\n", "{was_python}");
            assert!(!trial.has("/etc/systemd/system/caddy.service.d/gamecore.conf"));
            assert!(trial.whole.is_on("caddy.service"));
        }
        trial.uninstall();
        assert_eq!(trial.pc.text(CADDYFILE).unwrap().unwrap(), "my.site\n");
        assert!(trial.whole.is_on("caddy.service") && trial.has("/var/lib/caddy/pki"));
    }
}

// spec 11 R69
#[test]
fn a_service_the_owner_had_on_is_never_switched_off() {
    let units = ["cpupower.service", "sshd.service", "bluetooth.service"];
    let trial = Trial::new();
    for unit in units {
        trial.switch_on(unit);
    }
    trial.install("1");
    trial.install("0");
    trial.install("1");
    trial.uninstall();
    for unit in units {
        assert!(trial.whole.is_on(unit), "{unit}");
    }
    assert_eq!(trial.left(), Vec::<String>::new());
}

// spec 11 R78
#[test]
fn an_account_nobody_can_sign_in_to_stops_the_install_before_it_changes_anything() {
    let trial = Trial::new();
    trial.whole.fake.behave(|pc| {
        pc.answers.iter_mut().find(|(question, _)| question == "passwd -S").unwrap().1 = "player L".into();
    });
    let given = Values::from([("CONSOLE_MODE".into(), "0".into())]);
    let error = engine::install(&trial.system, Request { given, ..Request::default() }, &quiet).unwrap_err();
    assert!(error.to_string().contains("sudo passwd player"), "{error:#}");
    assert!(trial.left().is_empty() && Record::open(&trial.system.state_dir()).unwrap().is_empty());
}
