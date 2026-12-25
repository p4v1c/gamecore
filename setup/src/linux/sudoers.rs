//! What the player's account may ask of root without a password: whole command lines, each of a program only
//! root can replace.

use std::fmt::Write;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{
    pc::{Pc, fill},
    root_programs::{CATALOGUE, packs_of},
    written::Wanted,
};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Say, Step},
};

const HELPER: &str = "/usr/lib/gamecore/gamecore-helper";
const SELECT: &str = "/usr/lib/gamecore/gamecore-session select";
/// sudo reads every file of the folder whose name has no dot.
const RULES: &str = "/etc/sudoers.d/gamecore";
const TRIAL: &str = "/var/lib/gamecore/sudoers.new";

pub struct Sudoers(pub Pc);

/// The verbs of the helper a pack needs.
fn verbs(pack: &Value) -> Vec<&'static str> {
    let has = |path: &str| pack.pointer(path).and_then(Value::as_array).is_some_and(|list| !list.is_empty());
    let mut verbs = Vec::new();
    if pack.pointer("/linux/install/provider").is_some_and(|name| name == "pacman")
        || has("/linux/packages/pacman")
        || has("/linux/install/requires")
    {
        verbs.extend(["install-packages", "remove-packages"]);
    }
    if has("/usb") || has("/linux/usb") {
        verbs.extend(["udev", "remove-udev"]);
    }
    if pack.pointer("/linux/hostAccess").is_some() {
        verbs.extend(["host-access", "remove-host-access"]);
    }
    verbs
}

fn commands(settings: &Settings, packs: &[(String, Value)]) -> Vec<String> {
    let mut lines: Vec<_> =
        ["suspend", "poweroff", "reboot"].iter().map(|verb| format!("{HELPER} {verb}")).collect();
    for (id, pack) in packs {
        lines.extend(verbs(pack).into_iter().map(|verb| format!("{HELPER} {verb} {id}")));
    }
    let systemctl = |verb: &str, unit: &str| format!("/usr/bin/systemctl {verb} {unit}.service");
    lines.push("/usr/bin/systemctl start --no-block gamecore-update.service".to_owned());
    lines.push("/usr/bin/udevadm trigger".to_owned());
    if settings.mode == Mode::Console {
        for speed in ["powersave", "performance"] {
            lines.push(format!("/usr/bin/cpupower frequency-set -g {speed}"));
        }
        for words in ["gamecore", "gamecore --restart-dm", "desktop", "desktop --once --restart-dm"] {
            lines.push(format!("{SELECT} {words}"));
        }
    } else {
        for unit in ["gamecore-backend", "caddy", "bluetooth"] {
            lines.extend([systemctl("start", unit), systemctl("stop", unit)]);
        }
    }
    lines
}

impl Sudoers {
    fn wanted(&self, settings: &Settings) -> Result<Wanted> {
        // Of root's own copy: the one in the program folder is the player's in an old install.
        let packs = packs_of(&self.0.file(CATALOGUE))?;
        let mut text = "# Written by the installer of GameCore, and again by every update.\n".to_owned();
        let mut commands = commands(settings, &packs);
        commands.sort();
        for command in commands {
            writeln!(text, "@PLAYER@ ALL=(root) NOPASSWD: {command}")?;
        }
        Ok(Wanted { mode: 0o440, ..Wanted::new(RULES, fill(&text, settings)?) })
    }
}

impl Step for Sudoers {
    fn name(&self) -> &'static str {
        "rights"
    }

    fn label(&self) -> &'static str {
        "What GameCore may ask of the system"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(self.0.differing(&[self.wanted(settings)?]))
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let wanted = self.wanted(settings)?;
        // Read by sudo's own tool first: one wrong file there, and nobody on this PC is root any more.
        let trial = self.0.file(TRIAL);
        super::written::write(&trial, &wanted.content, 0o440)?;
        let checked = self.0.ask("visudo", &["-cf", &trial.to_string_lossy()]);
        super::written::remove(&trial)?;
        let checked = checked.context("visudo")?;
        if !checked.is_success() {
            bail!("the rights were refused by visudo: {}", checked.complaint());
        }
        self.0.write_all(self.name(), record, &[wanted]).map(drop)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        self.0.put_back(self.name(), record).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::linux::testing::{install, pc, quiet, settings, settings_with};

    fn packs() -> Vec<(String, Value)> {
        vec![
            ("nes".into(), json!({"linux": {"install": {"provider": "pacman", "packages": ["retroarch"]}}})),
            ("ppsspp".into(), json!({"linux": {"install": {"provider": "flatpak"}}, "usb": [{"note": "n"}]})),
            (
                "xenia".into(),
                json!({"linux": {"install": {"requires": ["wine"]}, "hostAccess": {"uinput": true}}}),
            ),
        ]
    }

    // spec 07 R47
    #[test]
    fn every_line_is_one_command_of_a_program_only_root_can_replace() {
        let folder = tempfile::tempdir().unwrap();
        for given in [vec![], vec![("CONSOLE_MODE", "0")]] {
            let settings = settings_with(folder.path(), &given);
            for line in commands(&settings, &packs()) {
                assert!(line.starts_with("/usr/bin/") || line.starts_with("/usr/lib/gamecore/"), "{line}");
                assert!(!line.contains(['*', '?', '[', ',', '\\', '=', ':']), "{line}");
                assert!(line.contains(' '), "without words any would do: {line}");
            }
        }
    }

    // spec 08 R32
    #[test]
    fn the_lines_are_the_words_the_server_says() {
        let folder = tempfile::tempdir().unwrap();
        let lines = commands(&settings(folder.path()), &[]);
        for words in [
            "/usr/lib/gamecore/gamecore-helper suspend",
            "/usr/bin/cpupower frequency-set -g powersave",
            "/usr/bin/udevadm trigger",
        ] {
            assert!(lines.iter().any(|line| line == words), "{words}");
        }
    }

    #[test]
    fn a_pack_is_named_for_what_it_needs() {
        let folder = tempfile::tempdir().unwrap();
        let lines = commands(&settings(folder.path()), &packs()).join("\n");
        assert!(lines.contains("gamecore-helper install-packages nes\n"));
        assert!(lines.contains("gamecore-helper udev ppsspp\n"));
        for verb in ["install-packages", "remove-packages", "host-access", "remove-host-access"] {
            assert!(lines.contains(&format!("gamecore-helper {verb} xenia\n")), "{verb}");
        }
        assert!(!lines.contains("install-packages ppsspp") && !lines.contains("udev nes"));
    }

    #[test]
    fn a_text_visudo_refuses_is_never_put_in_place() {
        let (folder, pc, fake) = pc();
        let (step, settings) = (Sudoers(pc.clone()), settings(folder.path()));
        let mut record = Record::open(folder.path()).unwrap();
        fake.behave(|pc| pc.failing.push("visudo".into()));
        assert!(step.apply(&settings, &mut record, &quiet).is_err());
        assert!(!pc.file(RULES).exists() && !pc.file(TRIAL).exists());
        fake.behave(|pc| pc.failing.clear());
        install(&step, &settings, &mut record);
        step.undo(&record, &quiet).unwrap();
        assert!(!pc.file(RULES).exists());
    }
}
