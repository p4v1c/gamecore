//! The steps that write files and tell the system so: units, rules, settings. Their text is in
//! `install/linux/` and goes into this program when it is built: nothing is read from a folder.

use std::collections::BTreeMap;

use anyhow::Result;

use super::{
    former,
    pc::{Pc, fill},
    written::{Wanted, remove},
};
use crate::{
    environment::systemd_line,
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

macro_rules! text {
    ($name:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../install/linux/", $name))
    };
}
pub(super) use text;

pub struct FileStep {
    pub pc: Pc,
    pub name: &'static str,
    pub label: &'static str,
    pub is_core: bool,
    pub is_console_only: bool,
    pub files: fn(&Pc, &Settings) -> Result<Vec<Wanted>>,
    /// Once they are written, and once they are gone. Waits for no unit: the repair of a cut update asks for it
    /// while the PC starts.
    pub tell: fn(&Pc, is_there: bool) -> Result<()>,
}

/// Units, by themselves or with others. A service that runs is never stopped here: an update runs under one.
fn units_changed(pc: &Pc, _is_there: bool) -> Result<()> {
    pc.must("systemctl", &["daemon-reload"]).map(drop)
}

/// The server, which the player's account runs, the units of the interface, which no home folder holds, and the
/// right of the sound to go before the games.
pub fn server(pc: &Pc) -> FileStep {
    FileStep {
        pc: pc.clone(),
        name: "server",
        label: "GameCore's service",
        is_core: true,
        is_console_only: false,
        files: server_files,
        tell: units_changed,
    }
}

const LIMITS: &str = "/etc/security/limits.d/90-gamecore.conf";
const KEYS: &str = "/etc/systemd/system/gamecore-backend.service.d/override.conf";

fn server_files(pc: &Pc, settings: &Settings) -> Result<Vec<Wanted>> {
    let unit = |path: &str, text: &str| fill(text, settings).map(|text| Wanted::new(path, text));
    let mut files = vec![
        unit("/etc/systemd/system/gamecore-backend.service", text!("gamecore-backend.service"))?,
        unit("/etc/systemd/user/gamecore-session.target", text!("gamecore-session.target"))?,
        unit("/etc/systemd/user/gamecore-ui.service", text!("gamecore-ui.service"))?,
        unit(LIMITS, text!("limits.conf"))?,
    ];
    let keys = keys(&pc.text(KEYS)?.unwrap_or_default(), settings)?;
    if !keys.is_empty() {
        files.push(Wanted { mode: 0o600, ..Wanted::new(KEYS, keys) });
    }
    Ok(files)
}

/// The keys of the sites that know the covers. One that was not given today keeps its value: the installer
/// never shows them, and an update knows none.
fn keys(present: &str, settings: &Settings) -> Result<String> {
    let mut lines = BTreeMap::new();
    for line in present.lines().filter(|line| line.starts_with("Environment=")) {
        let name = line.trim_start_matches("Environment=").trim_start_matches('"').split('=').next();
        lines.insert(name.unwrap_or_default().to_owned(), line.to_owned());
    }
    for (name, key) in &settings.scraper_keys {
        lines.insert((*name).to_owned(), systemd_line(name, key.reveal())?);
    }
    if lines.is_empty() {
        return Ok(String::new());
    }
    Ok(format!("[Service]\n{}\n", lines.into_values().collect::<Vec<_>>().join("\n")))
}

/// What SDDM starts, and the way back after a trip to the desktop. Which session it opens is another step: an
/// update must not take a PC away from the desktop its owner chose since.
pub fn session_entry(pc: &Pc) -> FileStep {
    FileStep {
        pc: pc.clone(),
        name: "session-entry",
        label: "Session of GameCore",
        is_core: true,
        is_console_only: true,
        files: |_, _| {
            let rearm = "/etc/systemd/system/gamecore-rearm-console.service";
            Ok(vec![
                Wanted::new("/usr/share/xsessions/gamecore.desktop", text!("gamecore-session.desktop")),
                Wanted::new(rearm, text!("gamecore-rearm-console.service")),
            ])
        },
        tell: units_changed,
    }
}

/// Sleep and wake.
pub fn rest_mode(pc: &Pc) -> FileStep {
    FileStep {
        pc: pc.clone(),
        name: "rest-mode",
        label: "Rest mode",
        is_core: false,
        is_console_only: true,
        files: |_, _| {
            Ok(vec![
                Wanted::program("/usr/lib/gamecore/gamecore-wake-setup", text!("gamecore-wake-setup")),
                Wanted::new("/etc/systemd/system/gamecore-wake.service", text!("gamecore-wake.service")),
                Wanted::new("/etc/udev/rules.d/90-gamecore-wake.rules", text!("90-gamecore-wake.rules")),
                Wanted::new("/etc/systemd/logind.conf.d/90-gamecore.conf", text!("logind.conf")),
            ])
        },
        tell: |pc, is_there| {
            units_changed(pc, is_there)?;
            if is_there {
                pc.must("systemctl", &["enable", "gamecore-wake.service"])?;
                pc.must("systemctl", &["restart", "--no-block", "gamecore-wake.service"])?;
            } else {
                // Its file is gone, and the link to it stays otherwise.
                let link = "/etc/systemd/system/multi-user.target.wants/gamecore-wake.service";
                remove(&pc.file(link))?;
            }
            pc.must("udevadm", &["control", "--reload-rules"])?;
            // spec 11 R66: never restarted, which would end the session. An old one reads it at the next start.
            let can =
                pc.ask("systemctl", &["show", "-p", "CanReload", "--value", "systemd-logind.service"])?;
            if can.stdout.trim() == "yes" {
                pc.must("systemctl", &["reload", "systemd-logind.service"])?;
            }
            Ok(())
        },
    }
}

/// The clock of the processor and of an AMD card. The service that sets the first one is in `services.rs`.
pub fn full_speed(pc: &Pc) -> FileStep {
    FileStep {
        pc: pc.clone(),
        name: "full-speed",
        label: "Full speed for the games",
        is_core: false,
        is_console_only: true,
        files: |pc, _| {
            let gpu = Wanted::new("/etc/udev/rules.d/99-gamecore-gpu.rules", text!("99-gamecore-gpu.rules"));
            let mut files = vec![gpu];
            if has_governor(pc) {
                let path = "/etc/systemd/system/cpupower.service.d/gamecore.conf";
                files.push(Wanted::new(path, text!("cpupower.conf")));
            }
            Ok(files)
        },
        tell: |pc, is_there| {
            units_changed(pc, is_there)?;
            pc.must("udevadm", &["control", "--reload-rules"])?;
            if !has_governor(pc) {
                return Ok(());
            }
            let known = pc.text(&format!("{CPUFREQ}/scaling_available_governors"))?.unwrap_or_default();
            if !is_there && known.split_whitespace().any(|name| name == "schedutil") {
                pc.must("cpupower", &["frequency-set", "-g", "schedutil"])?;
            }
            // One the owner had on sets the speed of the owner again.
            let verb = if is_there { "restart" } else { "try-restart" };
            pc.must("systemctl", &[verb, "--no-block", "cpupower.service"]).map(drop)
        },
    }
}

const CPUFREQ: &str = "/sys/devices/system/cpu/cpu0/cpufreq";

/// A virtual machine and some processors have none.
pub fn has_governor(pc: &Pc) -> bool {
    pc.file(CPUFREQ).is_dir() && pc.has("cpupower")
}

impl FileStep {
    /// Files of this step the edition before wrote, which noted none of them. Whatever bears our name is ours.
    fn of_the_former(&self, record: &Record) -> Result<Vec<String>> {
        let settings = if former::was_there(record) {
            Settings::installed(record, &self.pc.system.facts())?
        } else {
            None
        };
        let Some(settings) = settings else { return Ok(vec![]) };
        let files = (self.files)(&self.pc, &settings)?.into_iter().map(|file| file.path);
        Ok(files.filter(|path| path.contains("gamecore") && self.pc.file(path).exists()).collect())
    }
}

impl Step for FileStep {
    fn name(&self) -> &'static str {
        self.name
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn is_core(&self) -> bool {
        self.is_core
    }

    fn is_console_only(&self) -> bool {
        self.is_console_only
    }

    fn is_recorded(&self, record: &Record) -> bool {
        // An error is for the undoing to tell.
        record.step(self.name).is_some() || self.of_the_former(record).is_ok_and(|files| !files.is_empty())
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(self.pc.differing(&(self.files)(&self.pc, settings)?))
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        self.pc.write_all(self.name, record, &(self.files)(&self.pc, settings)?)?;
        (self.tell)(&self.pc, true)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        self.pc.put_back(self.name, record)?;
        for path in self.of_the_former(record)? {
            remove(&self.pc.file(&path))?;
        }
        (self.tell)(&self.pc, false)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::*;
    use crate::linux::testing::{install, pc, quiet, settings, settings_with};

    // spec 11 R10
    #[test]
    fn a_key_is_written_for_root_alone_and_one_that_is_not_given_stays() {
        let (folder, pc, _) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let step = server(&pc);
        let first = settings_with(folder.path(), &[("TGDB_API_KEY", "a%b"), ("SS_USER", "me")]);
        let plan = install(&step, &first, &mut record);
        assert!(!plan.join(" ").contains("a%b"));
        let mode = fs::metadata(pc.file(KEYS)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        install(&step, &settings_with(folder.path(), &[("SS_USER", "other")]), &mut record);
        // A repair, and an update, know none.
        assert!(step.plan(&settings(folder.path()), &record).unwrap().is_empty());
        let text = pc.text(KEYS).unwrap().unwrap();
        assert!(text.contains(r#"Environment="THEGAMESDB_API_KEY=a%%b""#), "{text}");
        assert!(text.contains(r#"Environment="SCREENSCRAPER_USER=other""#) && !text.contains("=me"));
        let kept = fs::read_to_string(folder.path().join("install-manifest.json")).unwrap();
        assert!(!kept.contains("a%"));
        step.undo(&record, &quiet).unwrap();
        assert!(!pc.file(KEYS).exists());
    }

    #[test]
    fn pads_and_bluetooth_adapters_may_wake_the_pc_and_a_keyboard_may_not() {
        let sysfs = tempfile::tempdir().unwrap();
        let usb = |name: &str, below: &str| {
            let device = sysfs.path().join("devices").join(name);
            std::fs::create_dir_all(device.join("power")).unwrap();
            std::fs::write(device.join("idVendor"), "054c").unwrap();
            std::fs::write(device.join("idProduct"), "0ce6").unwrap();
            std::fs::write(device.join("power/wakeup"), "disabled\n").unwrap();
            std::fs::create_dir_all(device.join(below)).unwrap();
            device
        };
        let class = sysfs.path().join("class");
        std::fs::create_dir_all(class.join("input")).unwrap();
        std::fs::create_dir_all(class.join("bluetooth")).unwrap();
        // The bit of BTN_SOUTH; the keyboard, a wrong one, has it too.
        for (name, input, keys) in [
            ("pad", "input1", "1000000000000 0 0 0 0"),
            ("keyboard", "input2", "1000000000000 0 0 0 fffffffffffffffe"),
        ] {
            let folder = usb(name, input).join(input);
            std::fs::create_dir(folder.join("capabilities")).unwrap();
            std::fs::write(folder.join("capabilities/key"), keys).unwrap();
            std::os::unix::fs::symlink(&folder, class.join("input").join(input)).unwrap();
        }
        let adapter = usb("adapter", "bluetooth/hci0").join("bluetooth/hci0");
        std::os::unix::fs::symlink(&adapter, class.join("bluetooth/hci0")).unwrap();

        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../install/linux/gamecore-wake-setup");
        let ran = std::process::Command::new("bash").arg(script).env("GAMECORE_SYSFS", sysfs.path()).status();
        assert!(ran.unwrap().success());
        let state = |name: &str| {
            std::fs::read_to_string(sysfs.path().join("devices").join(name).join("power/wakeup")).unwrap()
        };
        assert_eq!(["pad", "adapter", "keyboard"].map(state), ["enabled\n", "enabled\n", "disabled\n"]);
    }

    // spec 11 R62
    #[test]
    fn what_falls_is_started_again_and_what_was_closed_is_not() {
        let server = text!("gamecore-backend.service");
        assert!(
            server.contains("\nRestart=always\nRestartSec=1\n")
                && server.contains("\nStartLimitIntervalSec=0\n")
        );
        let interface = text!("gamecore-ui.service");
        assert!(interface.contains("\nRestart=on-failure\nRestartSec=3\n"));
        // Told to end with its helpers, Electron dumps its memory and "failed" is what stays.
        assert!(interface.contains("\nKillMode=mixed\n"));
    }

    #[test]
    fn the_units_know_the_folders_the_port_and_the_mode() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let given = [("WEB_PORT", "9000"), ("CONSOLE_MODE", "0")];
        install(&server(&pc), &settings_with(folder.path(), &given), &mut record);
        let unit = pc.text("/etc/systemd/system/gamecore-backend.service").unwrap().unwrap();
        for line in
            ["User=player", "GAMECORE_BACKEND_PORT=9000", "GAMECORE_CONSOLE_MODE=0", "KillMode=process"]
        {
            assert!(unit.contains(line), "{line}");
        }
        assert!(!unit.contains('@'));
        assert!(fake.asked().contains(&"/usr/bin/systemctl daemon-reload".to_owned()));
    }

    // The voices of a call broke up behind a game busy on every core.
    #[test]
    fn sound_may_go_before_the_games_until_the_uninstall() {
        for mode in ["0", "1"] {
            let (folder, pc, _) = pc();
            let mut record = Record::open(folder.path()).unwrap();
            let step = server(&pc);
            install(&step, &settings_with(folder.path(), &[("CONSOLE_MODE", mode)]), &mut record);
            let limits = pc.text(LIMITS).unwrap().unwrap();
            assert!(limits.contains("\nplayer - rtprio 88\nplayer - nice -11\n"), "{limits}");
            let unit = pc.text("/etc/systemd/system/gamecore-backend.service").unwrap().unwrap();
            assert!(unit.contains("\nLimitRTPRIO=0:20\n"), "a game must not start with it");
            step.undo(&record, &quiet).unwrap();
            assert!(!pc.file(LIMITS).exists());
        }
    }

    // spec 11 R66
    #[test]
    fn logind_is_reloaded_where_it_can_and_never_restarted() {
        for (answer, count) in [("yes", 1), ("no", 0)] {
            let (folder, pc, fake) = pc();
            fake.behave(|pc| pc.answers.push(("CanReload".into(), answer.into())));
            let mut record = Record::open(folder.path()).unwrap();
            install(&rest_mode(&pc), &settings(folder.path()), &mut record);
            let asked = fake.asked();
            assert_eq!(asked.iter().filter(|line| line.contains("reload systemd-logind")).count(), count);
            assert!(!asked.iter().any(|line| line.contains("restart systemd-logind")));
        }
    }

    #[test]
    fn the_speed_of_a_processor_that_has_one_speed_is_left_alone() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        install(&full_speed(&pc), &settings(folder.path()), &mut record);
        assert!(!fake.asked().iter().any(|line| line.contains("cpupower")));
        fs::create_dir_all(pc.file(CPUFREQ)).unwrap();
        fs::create_dir_all(pc.file("/usr/bin")).unwrap();
        fs::write(pc.file("/usr/bin/cpupower"), "").unwrap();
        fs::write(pc.file(&format!("{CPUFREQ}/scaling_available_governors")), "performance schedutil\n")
            .unwrap();
        install(&full_speed(&pc), &settings(folder.path()), &mut record);
        fake.asked();
        full_speed(&pc).undo(&record, &quiet).unwrap();
        let asked = fake.asked();
        assert!(asked.iter().any(|line| line.ends_with("cpupower frequency-set -g schedutil")));
        assert!(asked.last().unwrap().ends_with("try-restart --no-block cpupower.service"));
    }
}
