//! What the Python edition left on this PC: its files that this one does not replace, and what it noted for
//! its own uninstaller. Its record is read by `crate::former`.

use std::fs;

use anyhow::{Context, Result};
use serde_json::Value;

use super::{
    account,
    pc::Pc,
    services, web_front,
    written::{remove, write},
};
use crate::{
    former::STEP,
    record::Record,
    settings::{Mode, Settings},
    system::{Also, Said, Say, Step},
};

pub fn value<'a>(record: &'a Record, key: &str) -> Option<&'a str> {
    record.step(STEP)?.get(key)?.as_str().filter(|text| !text.is_empty())
}

/// `KEY=1` in its manifest.
pub fn is_set(record: &Record, key: &str) -> bool {
    value(record, key) == Some("1")
}

/// Whether it installed this PC, also when this edition was installed over it since.
pub fn was_there(record: &Record) -> bool {
    record.step(STEP).is_some()
}

/// Its note has been acted upon: what the owner does from now on is not undone in its name.
pub fn spend(record: &mut Record, key: &str) -> Result<()> {
    if value(record, key).is_some() { record.write(STEP, key, "".into()) } else { Ok(()) }
}

pub fn list(record: &Record, name: &str) -> Vec<String> {
    let noted = record.step(STEP).and_then(|noted| noted.get(name)?.as_array());
    noted.into_iter().flatten().filter_map(|it| it.as_str().map(str::to_owned)).collect()
}

/// The file it kept before it wrote its own, whose place the manifest names.
pub fn backup(pc: &Pc, record: &Record, key: &str) -> Result<Option<String>> {
    match value(record, key) {
        Some(path) => pc.text(path),
        None => Ok(None),
    }
}

/// Folder, and the names in it that this edition writes too.
const FOLDERS: [(&str, &[&str]); 4] = [
    (
        "/usr/local/bin",
        &[
            "gamecore-setup",
            "gamecore-addon",
            "gamecore-app",
            "gamecore-emu",
            "gamecore-port",
            "gamecore-session-select",
        ],
    ),
    (
        "/etc/systemd/system",
        &[
            "gamecore-backend.service",
            "gamecore-guard.service",
            "gamecore-rearm-console.service",
            "gamecore-update.service",
            "gamecore-wake.service",
        ],
    ),
    ("/etc/systemd/system/graphical.target.wants", &["gamecore-rearm-console.service"]),
    ("/etc/sudoers.d", &[]),
];
const FILES: [&str; 3] = [
    "/etc/sddm.conf.d/zz-gamecore-display.conf",
    "/etc/udev/rules.d/99-ds4-controllers.rules",
    // In our own unit now, and it would win over it.
    "/etc/systemd/system/gamecore-backend.service.d/sound.conf",
];

/// Units in the player's folder: they would win over ours, or start scripts that are gone. The server does now
/// what the bridge and the two timers did.
const USER_UNITS: &str = "cd \"$HOME/.config/systemd/user\" 2>/dev/null || exit 0
for unit in gamepad-tv-bridge.service azahar-layout-toggle.service melonds-layout-toggle.service \
    gamecore-lutris-setup.timer gamecore-lutris-setup.service \
    gamecore-rpcs3-smart-sync.timer gamecore-rpcs3-smart-sync.service; do
    case $unit in *-layout-toggle.service) grep -qsF .local/share/gamecore/layout-toggle/ $unit || continue;; esac
    [ -e $unit ] || continue
    systemctl --user disable --now $unit 2>/dev/null
    rm -f $unit *.target.wants/$unit
done
rm -f gamecore-ui.service gamecore-session.target gamecore-session.target.wants/gamecore-ui.service
systemctl --user daemon-reload 2>/dev/null || true";

/// The rest it had there. Its settings of the emulators are put back by the step of the player's folder.
const COMPANIONS: &str = "cd \"$HOME\" || exit 1
rm -rf .mozilla/firefox/youtube-tv .mozilla/firefox/twitch-tv .local/share/gamecore/layout-toggle
if [ \"$1\" = venv ]; then rm -rf .venv; fi
cd .config/systemd/user 2>/dev/null || exit 0
for unit in embertv.service $(find . -maxdepth 1 -name 'gamecore-*.*' -printf '%f '); do
    systemctl --user disable --now $unit 2>/dev/null
    rm -rf $unit *.wants/$unit
done
systemctl --user daemon-reload 2>/dev/null || true";

/// Noted for a console alone.
pub const WAS_CONSOLE: &str = "KIOSK_SESSION";
const LINGER: &str = "LINGER_ENABLED";
const RECEIPT: &str = "/var/lib/gamecore/layout-access.json";
const PTRACE: &str = "/etc/sysctl.d/90-gamecore-layout-ptrace.conf";

pub struct Former(pub Pc);

impl Former {
    /// What it noted of its console, and was given back: the steps of a console are undone before this one.
    fn spent(&self, settings: &Settings, record: &Record) -> Vec<&'static str> {
        if settings.mode == Mode::Console {
            return vec![];
        }
        let mut spent = services::given_back(&self.0, record);
        if value(record, WAS_CONSOLE).is_some() && !web_front::is_trusted(&self.0) {
            spent.push(WAS_CONSOLE);
        }
        spent.extend(Some(LINGER).filter(|key| is_set(record, key)));
        spent
    }

    /// `ours`: also the names this edition uses too, which it did not come to replace.
    fn left(&self, ours: bool) -> Vec<String> {
        let mut found = Vec::new();
        for (folder, kept) in FOLDERS {
            let Ok(entries) = fs::read_dir(self.0.file(folder)) else { continue };
            for name in entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()) {
                let unit = name.strip_suffix(".d").unwrap_or(&name);
                if name.starts_with("gamecore-") && (ours || !kept.contains(&unit)) {
                    found.push(format!("{folder}/{name}"));
                }
            }
        }
        found.extend(FILES.into_iter().filter(|path| self.0.file(path).exists()).map(str::to_owned));
        found.sort();
        found
    }

    fn delete(&self, left: &[String]) -> Result<()> {
        for path in left {
            let file = self.0.file(path);
            if file.is_dir() && !platform::files::is_link(&file) {
                fs::remove_dir_all(&file).with_context(|| path.clone())?;
            } else {
                remove(&file)?;
            }
        }
        if !left.is_empty() {
            self.0.must("systemctl", &["daemon-reload"])?;
        }
        Ok(())
    }

    /// `hostAccess` of its packs: the module and rules of uinput, the right to look into another process, two
    /// groups. A file edited since stays.
    fn give_back_access(&self) -> Result<()> {
        let Some(text) = self.0.text(RECEIPT)? else { return Ok(()) };
        let receipt: Value = serde_json::from_str(&text).context(RECEIPT)?;
        for name in [
            "modules-load.d/gamecore-layout-toggle.conf",
            "udev/rules.d/70-gamecore-layout-uinput.rules",
            "sysctl.d/90-gamecore-layout-ptrace.conf",
        ] {
            let Some(noted) = receipt.get("files").and_then(|files| files.get(name)) else { continue };
            let path = format!("/etc/{name}");
            if self.0.text(&path)?.as_deref() != noted.get("installed").and_then(Value::as_str) {
                continue;
            }
            match noted.get("before").and_then(Value::as_str) {
                Some(before) => write(&self.0.file(&path), before.as_bytes(), 0o644)?,
                None => drop(remove(&self.0.file(&path))?),
            }
            let level = receipt.get("ptrace_before").and_then(Value::as_str);
            if path == PTRACE
                && let Some(level @ ("0" | "1" | "2" | "3")) = level
            {
                self.0.must("sysctl", &["-w", &format!("kernel.yama.ptrace_scope={level}")])?;
            }
        }
        for (group, key) in [("input", "input_users_added"), ("gamemode", "gamemode_users_added")] {
            let users = receipt.get(key).and_then(Value::as_array).into_iter().flatten();
            for user in users.filter_map(Value::as_str) {
                // Refused when the group went with its package, or the player with it.
                self.0.ask("gpasswd", &["-d", user, group])?;
            }
        }
        remove(&self.0.file(RECEIPT)).map(drop)
    }
}

impl Step for Former {
    /// Not the name its notes are under: the account and the packages are undone after this step, by them.
    fn name(&self) -> &'static str {
        "former-files"
    }

    fn label(&self) -> &'static str {
        "The edition before"
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some() || was_there(record)
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let mut plan: Vec<_> = self.left(false).iter().map(|path| format!("delete {path}")).collect();
        if !plan.is_empty() {
            plan.push(format!("delete its units in the folder of {}", settings.player));
        }
        if !self.spent(settings, record).is_empty() {
            plan.push("note that nothing of its console is left".to_owned());
        }
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        self.0.ask_as_player(settings, "sh", &["-c", USER_UNITS])?;
        self.delete(&self.left(false))?;
        for key in self.spent(settings, record) {
            if key == LINGER {
                self.0.must("loginctl", &["disable-linger", &settings.player])?;
            }
            spend(record, key)?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        // A PC this edition was never installed on, or whose old units came back with an old backup.
        self.delete(&self.left(true))?;
        self.give_back_access()?;
        for path in ["/etc/udev/rules.d/99-uinput.rules", "/etc/modules-load.d/uinput.conf"] {
            remove(&self.0.file(path))?;
        }
        for path in ["/opt/Twitch-TV", "/opt/gamepad-tv-bridge", "/opt/Stremio"] {
            let folder = self.0.file(path);
            if folder.is_dir() {
                fs::remove_dir_all(&folder).with_context(|| path.to_owned())?;
            }
        }
        for app in list(record, "flatpak-overrides") {
            // Refused for one that is not there any more.
            self.0.ask("flatpak", &["override", "--reset", &app])?;
        }
        let Some(settings) = Settings::installed(record, &self.0.system.facts())? else { return Ok(()) };
        if account::find(&self.0, &settings.player)?.is_none() {
            return Ok(());
        }
        self.0.ask_as_player(&settings, "sh", &["-c", USER_UNITS])?;
        let venv = if is_set(record, "BRIDGE_VENV_CREATED") { "venv" } else { "" };
        self.0.ask_as_player(&settings, "sh", &["-c", COMPANIONS, "sh", venv])?;
        if is_set(record, LINGER) {
            self.0.must("loginctl", &["disable-linger", &settings.player])?;
        }
        if settings.mode == Mode::Console {
            say(Said::Line("the next start asks for a password again".to_owned()));
        }
        Ok(())
    }
}

/// The emulators it installed for the whole system, which the player's account may not remove.
pub struct FormerEmulators(pub Pc);

impl Step for FormerEmulators {
    fn name(&self) -> &'static str {
        "former-emulators"
    }

    fn label(&self) -> &'static str {
        "Emulators of the edition before"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_recorded(&self, record: &Record) -> bool {
        !list(record, "flatpak-installed").is_empty()
    }

    fn goes(&self, also: Also) -> bool {
        also.emulators
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(vec![])
    }

    fn apply(&self, _settings: &Settings, _record: &mut Record, _say: Say) -> Result<()> {
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        for app in list(record, "flatpak-installed") {
            let gone = self.0.ask("flatpak", &["uninstall", "--system", "-y", "--noninteractive", &app])?;
            if !gone.is_success() {
                say(Said::Line(format!("{app}: {}", gone.complaint())));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{pc, quiet, settings};

    fn put(pc: &Pc, path: &str, text: &str) {
        write(&pc.file(path), text.as_bytes(), 0o644).unwrap();
    }

    const MANIFEST: &str = "USER_NAME=player\nGAMECORE_PATH=/opt/GameCore\nWEB_PORT=8765\nLINGER_ENABLED=1\n";

    #[test]
    fn what_this_edition_does_not_replace_goes_and_the_rest_stays() {
        let (folder, pc, fake) = pc();
        for path in [
            "/usr/local/bin/gamecore-restart",
            "/usr/local/bin/gamecore-addon",
            "/usr/local/bin/other",
            "/etc/systemd/system/gamecore-ui.service",
            "/etc/systemd/system/gamecore-backend.service.d/override.conf",
            "/etc/systemd/system/gamecore-backend.service.d/sound.conf",
            "/etc/sudoers.d/gamecore-power",
        ] {
            put(&pc, path, "x");
        }
        let (step, mut record) = (Former(pc.clone()), Record::open(folder.path()).unwrap());
        let settings = settings(folder.path());
        assert_eq!(step.plan(&settings, &record).unwrap().len(), 5);
        step.apply(&settings, &mut record, &quiet).unwrap();
        assert!(step.plan(&settings, &record).unwrap().is_empty());
        for kept in ["/usr/local/bin/gamecore-addon", "/usr/local/bin/other"] {
            assert!(pc.file(kept).exists(), "{kept}");
        }
        // The keys of the player are in it.
        assert!(pc.file("/etc/systemd/system/gamecore-backend.service.d/override.conf").exists());
        assert!(fake.asked().iter().any(|line| line == "/usr/bin/systemctl daemon-reload"));
    }

    #[test]
    fn its_units_go_and_those_of_the_player_stay() {
        let run = |script: &str, home: &std::path::Path| {
            let folder = home.join(".config/systemd/user");
            fs::create_dir_all(folder.join("timers.target.wants")).unwrap();
            for name in [
                "gamecore-lutris-setup.timer",
                "gamecore-rpcs3-smart-sync.service",
                "timers.target.wants/gamecore-lutris-setup.timer",
                "gamecore-addon-late.service",
                "syncthing.service",
            ] {
                fs::write(folder.join(name), "x").unwrap();
            }
            // No `systemctl` in it: this PC has its own units.
            let tools = home.join("bin");
            fs::create_dir_all(&tools).unwrap();
            for tool in ["rm", "grep", "find"] {
                let _ = std::os::unix::fs::symlink(format!("/usr/bin/{tool}"), tools.join(tool));
            }
            let shell = std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .env_clear()
                .envs([("HOME", home), ("PATH", tools.as_path())])
                .status();
            assert!(shell.unwrap().success());
            let mut left: Vec<_> = fs::read_dir(&folder)
                .unwrap()
                .flatten()
                .map(|entry| entry.file_name().into_string().unwrap())
                .filter(|name| name.ends_with(".service") || name.ends_with(".timer"))
                .collect();
            left.sort();
            assert_eq!(fs::read_dir(folder.join("timers.target.wants")).unwrap().count(), 0);
            left
        };
        let home = tempfile::tempdir().unwrap();
        assert_eq!(run(USER_UNITS, home.path()), ["gamecore-addon-late.service", "syncthing.service"]);
        assert_eq!(run(COMPANIONS, home.path()), ["syncthing.service"]);
    }

    // spec 11 R104
    #[test]
    fn a_pc_the_edition_before_installed_is_put_back_from_its_own_notes() {
        let (folder, pc, fake) = pc();
        fs::write(folder.path().join("manifest.env"), MANIFEST).unwrap();
        fs::write(folder.path().join("flatpak-overrides"), "org.ppsspp.PPSSPP\n").unwrap();
        put(&pc, "/etc/systemd/system/gamecore-backend.service", "x");
        put(&pc, "/etc/udev/rules.d/70-gamecore-layout-uinput.rules", "rule\n");
        put(&pc, "/etc/sysctl.d/90-gamecore-layout-ptrace.conf", "edited since\n");
        let receipt = serde_json::json!({
            "files": {
                "udev/rules.d/70-gamecore-layout-uinput.rules": {"before": null, "installed": "rule\n"},
                "sysctl.d/90-gamecore-layout-ptrace.conf": {"before": null, "installed": "ours\n"},
                "passwd": {"before": "evil", "installed": "x"},
            },
            "ptrace_before": "1",
            "input_users_added": ["player"],
        });
        put(&pc, RECEIPT, &receipt.to_string());
        fake.behave(|pc| {
            pc.answers.push(("getent".into(), "player:x:1000:1000::/home/player:/bin/sh".into()))
        });
        let record = Record::open(folder.path()).unwrap();
        let step = Former(pc.clone());
        assert!(step.is_recorded(&record));
        step.undo(&record, &quiet).unwrap();
        assert!(!pc.file("/etc/systemd/system/gamecore-backend.service").exists());
        assert!(!pc.file("/etc/udev/rules.d/70-gamecore-layout-uinput.rules").exists());
        assert!(pc.file("/etc/sysctl.d/90-gamecore-layout-ptrace.conf").exists());
        assert!(!pc.file("/etc/passwd").exists() && !pc.file(RECEIPT).exists());
        let asked = fake.asked().join("\n");
        for line in ["disable-linger player", "gpasswd -d player input", "override --reset org.ppsspp.PPSSPP"]
        {
            assert!(asked.contains(line), "{line} in {asked}");
        }
        assert!(!asked.contains("ptrace_scope"));
    }
}
