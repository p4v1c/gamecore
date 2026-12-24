//! Services of the system a console switches on at every start: its Bluetooth, its web page, its name on the
//! network, its SSH, its speed. What was on before is not ours, and is never switched off.

use anyhow::Result;

use super::{file_steps::has_governor, former, pc::Pc};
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
    /// The key of its manifest by which the edition before said that it had switched it on.
    pub former: &'static str,
    pub is_wanted: fn(&Pc, &Settings) -> bool,
}

/// In the record: it was off before us.
const WAS_OFF: &str = "was-off";
const CADDY: &str = "CADDY_WAS_ACTIVE";

pub fn all(pc: &Pc) -> [Service; 5] {
    let service = |name, label, units, former, is_wanted| Service {
        pc: pc.clone(),
        name,
        label,
        units,
        former,
        is_wanted,
    };
    [
        service("bluetooth", "Bluetooth", &["bluetooth.service"], "BLUETOOTH_ENABLED", |_, _| true),
        service("web-service", "Web page at every start", &["caddy.service"], CADDY, |_, _| true),
        service(
            "network-name-service",
            "Name of this PC on the network",
            &["avahi-daemon.service", "avahi-daemon.socket"],
            "AVAHI_ENABLED",
            |_, _| true,
        ),
        service("ssh", "SSH", &["sshd.service"], "SSHD_ENABLED", |_, settings| settings.ssh),
        service(
            "speed-service",
            "Speed of the processor at every start",
            &["cpupower.service"],
            "CPUPOWER_ENABLED",
            |pc, _| has_governor(pc),
        ),
    ]
}

/// The keys of the edition before whose service is off again.
pub fn given_back(pc: &Pc, record: &Record) -> Vec<&'static str> {
    all(pc).iter().filter(|it| it.is_formers(record) && !it.is_on()).map(|it| it.former).collect()
}

impl Service {
    fn unit(&self) -> &'static str {
        self.units.first().copied().unwrap_or_default()
    }

    fn switch_off(&self) -> Result<()> {
        let words: Vec<_> = ["disable", "--now"].iter().chain(self.units).copied().collect();
        self.pc.must("systemctl", &words).map(drop)
    }

    fn is_on(&self) -> bool {
        self.pc.is_on_at_start(self.unit()) || self.pc.runs(self.unit())
    }

    /// The edition before had switched it on.
    fn is_formers(&self, record: &Record) -> bool {
        if self.former != CADDY {
            return former::is_set(record, self.former);
        }
        // Its second run took its own page for "nothing before", also over the site it had put aside.
        former::value(record, CADDY) == Some("inactive")
            && former::value(record, "CADDYFILE_BACKUP").is_none()
    }

    fn is_ours(&self, record: &Record) -> bool {
        match record.step(self.name).and_then(|noted| noted.get(WAS_OFF)?.as_bool()) {
            Some(was_off) => was_off,
            None => self.is_formers(record),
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
        record.step(self.name).is_some() || self.is_formers(record)
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !(self.is_wanted)(&self.pc, settings) {
            let is_ours = self.is_ours(record) && self.pc.is_on_at_start(self.unit());
            return Ok(if is_ours { vec![format!("switch {} off", self.unit())] } else { vec![] });
        }
        let is_on = self.pc.is_on_at_start(self.unit()) && self.pc.runs(self.unit());
        Ok(if is_on { vec![] } else { vec![format!("switch {} on, now and at every start", self.unit())] })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        if !(self.is_wanted)(&self.pc, settings) {
            self.switch_off()?;
            // Somebody who switches it on by hand later is not undone.
            former::spend(record, self.former)?;
            return record.forget(self.name, WAS_OFF);
        }
        // On a second install "on" may be ours: the edition before said so.
        let was_off = !self.pc.is_on_at_start(self.unit()) || self.is_formers(record);
        record.note(self.name, WAS_OFF, was_off)?;
        self.pc.must("systemctl", &["enable", "--now", self.unit()]).map(drop)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        // Off already, or gone with its package: systemd would refuse.
        if self.is_ours(record) && self.is_on() { self.switch_off() } else { Ok(()) }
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
        let [bluetooth, _, _, ssh, _] = all(&pc);
        // On already: nothing to do and nothing noted.
        assert!(bluetooth.plan(&settings, &record).unwrap().is_empty());
        fake.behave(|pc| pc.failing.push("is-enabled --quiet sshd".into()));
        assert_eq!(ssh.plan(&settings, &record).unwrap().len(), 1);
        ssh.apply(&settings, &mut record, &quiet).unwrap();
        fake.asked();
        ssh.undo(&record, &quiet).unwrap();
        assert_eq!(fake.asked().last().unwrap(), "/usr/bin/systemctl disable --now sshd.service");
    }

    // spec 11 R69
    #[test]
    fn what_the_edition_before_switched_on_is_ours_too() {
        let (folder, pc, fake) = pc();
        let manifest = "USER_NAME=player\nBLUETOOTH_ENABLED=1\nSSHD_ENABLED=0\n";
        fs::write(folder.path().join("manifest.env"), manifest).unwrap();
        let record = Record::open(folder.path()).unwrap();
        let [bluetooth, _, _, ssh, _] = all(&pc);
        assert!(bluetooth.is_recorded(&record) && !ssh.is_recorded(&record));
        bluetooth.undo(&record, &quiet).unwrap();
        assert_eq!(fake.asked().last().unwrap(), "/usr/bin/systemctl disable --now bluetooth.service");
    }

    #[test]
    fn ssh_that_is_declined_later_goes_when_it_was_ours() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let [.., ssh, _] = all(&pc);
        let without = settings_with(folder.path(), &[("SSH", "0")]);
        assert!(ssh.plan(&without, &record).unwrap().is_empty());
        record.note("ssh", WAS_OFF, true).unwrap();
        assert_eq!(ssh.plan(&without, &record).unwrap(), ["switch sshd.service off"]);
        ssh.apply(&without, &mut record, &quiet).unwrap();
        assert!(fake.asked().last().unwrap().ends_with("disable --now sshd.service"));
        // The owner switches it on by hand.
        assert!(ssh.plan(&without, &record).unwrap().is_empty());
        ssh.undo(&record, &quiet).unwrap();
        assert!(!fake.asked().iter().any(|line| line.contains("disable")));
    }
}
