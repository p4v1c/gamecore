//! The pads: the group that may read them, and the rules that give them to it.

use std::fs;

use anyhow::Result;

use super::{
    file_steps::text,
    former,
    pc::Pc,
    written::{Wanted, remove},
};
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

pub struct Input(pub Pc);

const RULES: &str = "/etc/udev/rules.d";
const IN_GROUP: &str = "in-group";
/// Written by `gamecore-helper` for the packs that ask for it.
const UINPUT: &str = "/etc/modules-load.d/gamecore-uinput.conf";
const JOINED_GAMEMODE: &str = "/var/lib/gamecore/helper-gamemode";

fn rules() -> [Wanted; 1] {
    [Wanted::new("/etc/udev/rules.d/99-gamecore-input.rules", text!("99-gamecore-input.rules"))]
}

impl Input {
    fn is_in_group(&self, settings: &Settings) -> Result<bool> {
        let groups = self.0.ask("id", &["-nG", "--", &settings.player])?;
        Ok(groups.stdout.split_whitespace().any(|group| group == "input"))
    }

    /// Those of the packs too, whichever edition wrote them.
    fn delete_rules(&self) -> Result<()> {
        let Ok(entries) = fs::read_dir(self.0.file(RULES)) else { return Ok(()) };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_str().and_then(|name| name.get(2..)).is_some_and(|name| name.starts_with("-gamecore-"))
            {
                remove(&entry.path())?;
            }
        }
        Ok(())
    }

    fn tell_udev(&self) -> Result<()> {
        self.0.must("udevadm", &["control", "--reload-rules"])?;
        self.0.must("udevadm", &["trigger"]).map(drop)
    }
}

impl Step for Input {
    fn name(&self) -> &'static str {
        "input"
    }

    fn label(&self) -> &'static str {
        "Pads"
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some() || former::was_there(record)
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let mut plan = self.0.differing(&rules());
        if !self.is_in_group(settings)? {
            plan.push(format!("let {} read the pads (group input)", settings.player));
        }
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let was_in = self.is_in_group(settings)?;
        record.note(self.name(), IN_GROUP, was_in && !former::is_set(record, "INPUT_GROUP_ADDED"))?;
        if !was_in {
            self.0.must("usermod", &["-aG", "input", &settings.player])?;
        }
        self.0.write_all(self.name(), record, &rules())?;
        self.tell_udev()
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        self.delete_rules()?;
        remove(&self.0.file(UINPUT))?;
        if let Some(player) = self.0.text(JOINED_GAMEMODE)? {
            // Refused when the group went with its package.
            self.0.ask("gpasswd", &["-d", player.trim(), "gamemode"])?;
            remove(&self.0.file(JOINED_GAMEMODE))?;
        }
        let was_in = match record.step(self.name()).and_then(|noted| noted.get(IN_GROUP)?.as_bool()) {
            Some(was_in) => was_in,
            None => !former::is_set(record, "INPUT_GROUP_ADDED"),
        };
        if !was_in && let Some(player) = record.setting("ConsoleUser") {
            // Refused when somebody took the account out of it since.
            self.0.ask("gpasswd", &["-d", player, "input"])?;
        }
        self.tell_udev()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{pc, quiet, settings};

    #[test]
    fn the_group_goes_only_when_we_gave_it() {
        for (groups, is_taken_back) in [("player wheel", true), ("player input", false)] {
            let (folder, pc, fake) = pc();
            fake.behave(|pc| pc.answers.push(("id -nG".into(), groups.into())));
            let (step, settings) = (Input(pc.clone()), settings(folder.path()));
            let mut record = Record::open(folder.path()).unwrap();
            record.set_settings(settings.to_keep()).unwrap();
            step.apply(&settings, &mut record, &quiet).unwrap();
            assert_eq!(
                fake.asked().iter().any(|line| line.ends_with("usermod -aG input player")),
                is_taken_back
            );
            // What the helper gave for a pack goes too, and only that.
            if is_taken_back {
                for (path, text) in [(UINPUT, "uinput\n"), (JOINED_GAMEMODE, "player\n")] {
                    std::fs::create_dir_all(pc.file(path).parent().unwrap()).unwrap();
                    std::fs::write(pc.file(path), text).unwrap();
                }
            }
            step.undo(&record, &quiet).unwrap();
            assert!(!pc.file(UINPUT).exists() && !pc.file(JOINED_GAMEMODE).exists());
            let asked = fake.asked();
            for group in ["gamemode", "input"] {
                let line = format!("gpasswd -d player {group}");
                assert_eq!(asked.iter().any(|asked| asked.ends_with(&line)), is_taken_back, "{group}");
            }
            assert!(!pc.file("/etc/udev/rules.d/99-gamecore-input.rules").exists());
        }
    }

    #[test]
    fn nobody_outside_the_group_reads_a_keyboard_or_a_pad() {
        let text = text!("99-gamecore-input.rules");
        for rule in text.lines().filter(|line| !line.starts_with('#')) {
            assert!(rule.contains("MODE=\"0660\", GROUP=\"input\""), "{rule}");
        }
    }
}
