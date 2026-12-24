//! `<name of this PC>.local`: the system asks the network for it before the internet.

use anyhow::{Context, Result};

use super::{former, pc::Pc, written::write};
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

const FILE: &str = "/etc/nsswitch.conf";
const WORDS: &str = "mdns_minimal [NOTFOUND=return]";

pub struct NetworkName(pub Pc);

/// With ours before the first of `resolve` and `dns`, which would answer "nobody" for good. `None`: there is
/// nothing to add.
fn with_ours(text: &str) -> Option<String> {
    let line = text.lines().find(|line| line.trim_start().starts_with("hosts:"))?;
    if line.contains("mdns") {
        return None;
    }
    let words: Vec<_> = line.split_whitespace().collect();
    let at = words.iter().position(|word| ["resolve", "dns"].contains(word)).unwrap_or(words.len());
    let (before, after) = words.split_at_checked(at)?;
    let ours = [before, &[WORDS], after].concat().join(" ");
    Some(text.replacen(line, &ours, 1))
}

/// Without them. What somebody else changed since stays.
fn without_ours(text: &str) -> String {
    text.replacen(&format!(" {WORDS}"), "", 1)
}

impl Step for NetworkName {
    fn name(&self) -> &'static str {
        "network-name"
    }

    fn label(&self) -> &'static str {
        "Finding this PC by its name"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some() || former::value(record, "NSSWITCH_BACKUP").is_some()
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let text = self.0.text(FILE)?.unwrap_or_default();
        Ok(with_ours(&text).map(|_| format!("add mDNS to {FILE}")).into_iter().collect())
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let text = self.0.text(FILE)?.context(FILE)?;
        if let Some(changed) = with_ours(&text) {
            record.note(self.name(), "added", WORDS)?;
            write(&self.0.file(FILE), changed.as_bytes(), 0o644)?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        if let Some(text) = self.0.text(FILE)? {
            write(&self.0.file(FILE), without_ours(&text).as_bytes(), 0o644)?;
        }
        if let Some(backup) = former::value(record, "NSSWITCH_BACKUP") {
            super::written::remove(&self.0.file(backup))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{install, pc, quiet, settings};

    const ARCH: &str = "passwd: files systemd\nhosts: mymachines resolve [!UNAVAIL=return] files myhostname dns\nservices: files\n";

    #[test]
    fn the_name_is_asked_of_the_network_before_anything_that_answers_for_good() {
        let changed = with_ours(ARCH).unwrap();
        assert!(
            changed.contains("hosts: mymachines mdns_minimal [NOTFOUND=return] resolve [!UNAVAIL=return]")
        );
        assert_eq!(with_ours(&changed), None);
        assert_eq!(without_ours(&changed), ARCH);
        assert!(with_ours("hosts: files\n").unwrap().ends_with("files mdns_minimal [NOTFOUND=return]\n"));
        assert_eq!(with_ours("passwd: files\n"), None);
    }

    #[test]
    fn what_was_changed_since_stays() {
        let (folder, pc, _) = pc();
        write(&pc.file(FILE), ARCH.as_bytes(), 0o644).unwrap();
        let mut record = Record::open(folder.path()).unwrap();
        let step = NetworkName(pc.clone());
        install(&step, &settings(folder.path()), &mut record);
        let edited = pc.text(FILE).unwrap().unwrap().replace("services: files", "services: files db");
        write(&pc.file(FILE), edited.as_bytes(), 0o644).unwrap();
        step.undo(&record, &quiet).unwrap();
        assert_eq!(pc.text(FILE).unwrap().unwrap(), ARCH.replace("services: files", "services: files db"));
    }
}
