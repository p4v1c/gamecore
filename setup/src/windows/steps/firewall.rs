//! Who reaches GameCore from the network: private ones only, the web access and SSH. The home network is made
//! private: Windows holds it as public until somebody answers a question that a console never shows. The server
//! itself listens on this PC only and has no rule.

use anyhow::Result;
use serde_json::{Map, Value};

use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Say, Step},
    windows::win32::{
        firewall::{self, PROFILES},
        wmi::{self, Row},
    },
};

const WEB: &str = "GameCore - Web access";
const SSH: &str = "GameCore - SSH";
const SSH_PORT: u16 = 22;
/// `NetworkCategory` of `MSFT_NetConnectionProfile`.
const PUBLIC: i32 = 0;
const PRIVATE: i32 = 1;

pub struct Firewall;

fn rules(settings: &Settings) -> Vec<(&'static str, u16)> {
    let mut rules = vec![(WEB, settings.lan_port)];
    if settings.ssh && settings.mode == Mode::Console {
        rules.push((SSH, SSH_PORT));
    }
    rules
}

/// Of those connected now. A Wi-Fi joined later gets the same from the settings of GameCore.
fn networks(category: i32) -> Result<Vec<Row>> {
    let question = format!("SELECT * FROM MSFT_NetConnectionProfile WHERE NetworkCategory = {category}");
    wmi::rows(r"root\StandardCimv2", &question)
}

fn names(networks: &[Row]) -> String {
    networks.iter().map(|network| network.text("Name")).collect::<Vec<_>>().join(", ")
}

impl Step for Firewall {
    fn name(&self) -> &'static str {
        "configure-firewall"
    }

    fn label(&self) -> &'static str {
        "Firewall"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let mut changes = Vec::new();
        for (name, port) in rules(settings) {
            if !firewall::lets_in(name, port)? {
                changes.push(format!("allow TCP {port} on private networks ({name})"));
            }
        }
        if settings.mode == Mode::Console {
            for profile in PROFILES {
                if firewall::asks(profile)? {
                    changes.push(format!(
                        "keep the questions of the firewall off the games ({profile} networks)"
                    ));
                }
            }
        }
        for key in unwanted(settings, record) {
            changes.push(format!("undo: {key}"));
        }
        if settings.trusts_network == Some(true) {
            for network in networks(PUBLIC)? {
                changes.push(format!("treat the network {} as private (home)", network.text("Name")));
            }
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        for (name, port) in rules(settings) {
            if !firewall::lets_in(name, port)? {
                record.note(self.name(), name, true)?;
                firewall::let_in(name, port)?;
            }
        }
        let unwanted = unwanted(settings, record);
        for key in unwanted {
            if let Some(before) = record.step(self.name()).and_then(|noted| noted.get(&key)).cloned() {
                put_back(&Map::from_iter([(key.clone(), before)]), say)?;
                record.forget(self.name(), &key)?;
            }
        }
        if settings.mode == Mode::Console {
            for profile in PROFILES {
                if firewall::asks(profile)? {
                    record.note(self.name(), &format!("notify {profile}"), "True")?;
                    // What is blocked stays blocked: only the box goes, which a pad cannot close.
                    firewall::set_asks(profile, false)?;
                }
            }
        }
        self.trust_the_home_network(settings.trusts_network, record, say)
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        record.step(self.name()).map_or(Ok(()), |noted| put_back(noted, say))
    }
}

/// What was noted for a console and does not suit an application, or SSH once it is declined.
fn unwanted(settings: &Settings, record: &Record) -> Vec<String> {
    let wanted = rules(settings);
    let is_unwanted = |key: &&String| {
        (*key == SSH && !wanted.iter().any(|(name, _)| *name == SSH))
            || (key.starts_with("notify ") && settings.mode == Mode::Application)
    };
    record.step("configure-firewall").into_iter().flat_map(Map::keys).filter(is_unwanted).cloned().collect()
}

impl Firewall {
    fn trust_the_home_network(&self, trusts: Option<bool>, record: &mut Record, say: Say) -> Result<()> {
        let public = networks(PUBLIC)?;
        if public.is_empty() {
            return Ok(());
        }
        if let Some(stays) = stays_public(trusts, &names(&public)) {
            say(stays);
            return Ok(());
        }
        for network in public {
            record.note(self.name(), &format!("network {}", network.text("Name")), "Public")?;
            network.set("NetworkCategory", PRIVATE)?;
        }
        Ok(())
    }
}

/// `None`: the owner said that it is their home.
fn stays_public(trusts: Option<bool>, names: &str) -> Option<Said> {
    let shut =
        format!("phones and PCs cannot reach this PC while Windows holds the network {names} as public");
    match trusts {
        Some(true) => None,
        Some(false) => Some(Said::Line(shut)),
        None => Some(Said::Warning(format!("{shut} (TRUST_NETWORK=1 changes it)"))),
    }
}

fn put_back(noted: &Map<String, Value>, say: Say) -> Result<()> {
    for (key, before) in noted {
        match key.split_once(' ') {
            // "NotConfigured", as the Python edition may have noted, means that Windows asks.
            Some(("notify", profile)) => firewall::set_asks(profile, before.as_str() != Some("False"))?,
            Some(("network", name)) => {
                let mut here = networks(PRIVATE)?;
                here.retain(|network| network.text("Name") == name);
                if here.is_empty() {
                    say(Said::Line(format!(
                        "the network {name} is not connected: Windows keeps it as private"
                    )));
                }
                for network in here {
                    network.set("NetworkCategory", PUBLIC)?;
                }
            }
            _ if [WEB, SSH].contains(&key.as_str()) => firewall::remove(key)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::{record_of, settings};

    // spec 11 R35
    #[test]
    fn without_ssh_only_the_web_access_comes_in() {
        let mut settings = settings();
        assert_eq!(rules(&settings), [(WEB, 8443), (SSH, 22)]);
        settings.ssh = false;
        assert_eq!(rules(&settings), [(WEB, 8443)]);
    }

    // spec 11 R36
    #[test]
    fn a_network_nobody_vouched_for_stays_public_and_that_is_said() {
        assert_eq!(stays_public(Some(true), "Home"), None);
        assert!(matches!(stays_public(Some(false), "Cafe"), Some(Said::Line(text)) if text.contains("Cafe")));
        assert!(matches!(stays_public(None, "Cafe"), Some(Said::Warning(text)) if text.contains("Cafe")));
    }

    #[test]
    fn an_application_gives_back_what_was_of_the_console() {
        let folder = tempfile::tempdir().unwrap();
        // As the Python edition notes it.
        let text = r#"{"configure-firewall":{"GameCore - Web access":true,"GameCore - SSH":true,"notify Private":"NotConfigured","network Home":"Public"}}"#;
        let record = record_of(folder.path(), text);
        let mut settings = settings();
        assert!(unwanted(&settings, &record).is_empty());
        settings.ssh = false;
        assert_eq!(unwanted(&settings, &record), [SSH]);
        settings.mode = Mode::Application;
        assert_eq!(unwanted(&settings, &record), [SSH, "notify Private"]);
    }
}
