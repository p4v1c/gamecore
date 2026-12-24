//! Services of the system a console switches on at every start: its Bluetooth, its web page, its name on the
//! network, its SSH. What was on before is not ours, and is never switched off.

use anyhow::Result;

use super::{former, pc::Pc};
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

pub struct Service {
    pub pc: Pc,
    pub name: &'static str,
    pub label: &'static str,
    /// The first one is switched on; all of them are switched off.
    pub units: &'static [&'static str],
    /// `KEY=1` in the manifest of the edition before: it had switched it on.
    pub former: &'static str,
    pub is_wanted: fn(&Settings) -> bool,
}

/// In the record: it was off before us.
const WAS_OFF: &str = "was-off";

pub fn all(pc: &Pc) -> [Service; 4] {
    let service = |name, label, units, former, is_wanted| Service {
        pc: pc.clone(),
        name,
        label,
        units,
        former,
        is_wanted,
    };
    [
        service("bluetooth", "Bluetooth", &["bluetooth.service"], "BLUETOOTH_ENABLED", |_| true),
        service("web-service", "Web page at every start", &["caddy.service"], "CADDY_ENABLED", |_| true),
        service(
            "network-name-service",
            "Name of this PC on the network",
            &["avahi-daemon.service", "avahi-daemon.socket"],
            "AVAHI_ENABLED",
            |_| true,
        ),
        service("ssh", "SSH", &["sshd.service"], "SSHD_ENABLED", |settings| settings.ssh),
    ]
}

impl Service {
    fn unit(&self) -> &'static str {
        self.units.first().copied().unwrap_or_default()
    }

    fn switch_off(&self) -> Result<()> {
        let words: Vec<_> = ["disable", "--now"].iter().chain(self.units).copied().collect();
        self.pc.must("systemctl", &words).map(drop)
    }

    fn is_ours(&self, record: &Record) -> bool {
        match record.step(self.name).and_then(|noted| noted.get(WAS_OFF)?.as_bool()) {
            Some(was_off) => was_off,
            None => former::is_set(record, self.former),
        }
    }
}

impl Step for Service {
    fn name(&self) -> &'static str {
        self.name
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    // spec 11 R69: also what the edition before noted.
    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name).is_some() || former::is_set(record, self.former)
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !(self.is_wanted)(settings) {
            let is_ours = self.is_ours(record) && self.pc.is_on_at_start(self.unit());
            return Ok(if is_ours { vec![format!("switch {} off", self.unit())] } else { vec![] });
        }
        let is_on = self.pc.is_on_at_start(self.unit()) && self.pc.runs(self.unit());
        Ok(if is_on { vec![] } else { vec![format!("switch {} on, now and at every start", self.unit())] })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        if !(self.is_wanted)(settings) {
            return self.switch_off();
        }
        // On a second install "on" may be ours: the edition before said so.
        let was_off = !self.pc.is_on_at_start(self.unit()) || former::is_set(record, self.former);
        record.note(self.name, WAS_OFF, was_off)?;
        self.pc.must("systemctl", &["enable", "--now", self.unit()]).map(drop)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        if self.is_ours(record) { self.switch_off() } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::linux::testing::{pc, quiet, settings, settings_with};

    // spec 11 R69
    #[test]
    fn only_what_was_off_is_switched_off_again() {
        let (folder, pc, fake) = pc();
        let settings = settings(folder.path());
        let mut record = Record::open(folder.path()).unwrap();
        let [bluetooth, _, _, ssh] = all(&pc);
        // On already: nothing to do and nothing noted.
        assert!(bluetooth.plan(&settings, &record).unwrap().is_empty());
        fake.behave(|pc| pc.failing.push("is-enabled --quiet sshd".into()));
        assert_eq!(ssh.plan(&settings, &record).unwrap().len(), 1);
        ssh.apply(&settings, &mut record, &quiet).unwrap();
        fake.asked();
        ssh.undo(&record, &quiet).unwrap();
        assert_eq!(fake.asked(), ["/usr/bin/systemctl disable --now sshd.service"]);
    }

    // spec 11 R69
    #[test]
    fn what_the_edition_before_switched_on_is_ours_too() {
        let (folder, pc, fake) = pc();
        let manifest = "USER_NAME=player\nBLUETOOTH_ENABLED=1\nSSHD_ENABLED=0\n";
        fs::write(folder.path().join("manifest.env"), manifest).unwrap();
        let record = Record::open(folder.path()).unwrap();
        let [bluetooth, _, _, ssh] = all(&pc);
        assert!(bluetooth.is_recorded(&record) && !ssh.is_recorded(&record));
        bluetooth.undo(&record, &quiet).unwrap();
        assert_eq!(fake.asked(), ["/usr/bin/systemctl disable --now bluetooth.service"]);
    }

    #[test]
    fn ssh_that_is_declined_later_goes_when_it_was_ours() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let [.., ssh] = all(&pc);
        let without = settings_with(folder.path(), &[("SSH", "0")]);
        assert!(ssh.plan(&without, &record).unwrap().is_empty());
        record.note("ssh", WAS_OFF, true).unwrap();
        assert_eq!(ssh.plan(&without, &record).unwrap(), ["switch sshd.service off"]);
        ssh.apply(&without, &mut record, &quiet).unwrap();
        assert!(fake.asked().last().unwrap().ends_with("disable --now sshd.service"));
    }
}
