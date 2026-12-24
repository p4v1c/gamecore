//! Windows: makes the network a player joined private, when the owner said so at install. Spec 01 F16, R24.
//!
//! Windows keeps a new network public until somebody answers its question, which a console never shows. Our
//! firewall rules open private networks only: a phone could not reach the PC.

use std::{io, path::Path};

use platform::files;
use serde_json::{Map, Value, ser::PrettyFormatter};

use crate::{App, foundation::errors::Result};

/// Of the installer: what the uninstall puts back. Its step is the key, and never changes.
const RECORD: &str = "install-manifest.json";
const STEP: &str = "configure-firewall";

/// After a join, once the internet answers. Never undoes it: a failure is a line in the log. Blocks.
pub fn trust(app: &App, ssid: &str) {
    if !app.config.trusts_network {
        return;
    }
    match make_private(app, ssid) {
        Ok(None) => {}
        Ok(Some(name)) => {
            log::info!("the network just joined is private now: phones on it reach GameCore's web page");
            if let Err(error) = note(&app.paths.roots().state.join(RECORD), &name) {
                log::warn!("the uninstall will not make it public again: {}", error.words());
            }
        }
        Err(error) => log::warn!("the network just joined stays public: {}", error.words()),
    }
}

/// The name the system has for the network. `None`: nothing to change.
fn make_private(app: &App, ssid: &str) -> Result<Option<String>> {
    // Everybody can be on a network without a password.
    let points = app.machine.wifi.access_points(false)?;
    if !points.iter().any(|point| point.ssid == ssid && !point.security.is_empty()) {
        return Ok(None);
    }
    Ok(app.machine.wifi.trust_network(ssid)?)
}

/// What was noted before stays: that is the value of the PC before GameCore.
fn note(record: &Path, name: &str) -> Result<()> {
    let text = files::read_shared(record)?;
    // PowerShell 5.1 writes one now and then.
    let mut all: Map<String, Value> =
        serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text))?;
    let step = all.entry(STEP).or_insert_with(|| Map::new().into());
    let step =
        step.as_object_mut().ok_or_else(|| io::Error::other("the install record has another shape"))?;
    step.entry(format!("network {name}")).or_insert_with(|| "Public".into());
    let mut bytes = Vec::new();
    let mut writer =
        serde_json::Serializer::with_formatter(&mut bytes, PrettyFormatter::with_indent(b"    "));
    serde::Serialize::serialize(&all, &mut writer)?;
    files::write_atomically(record, &bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::{foundation::config::Config, server::testing::TestServer};

    /// The calls to the PC, and the record after it. `text`: the record before.
    fn after_a_join(answer: &str, ssid: &str, text: &str) -> (Vec<String>, String) {
        let server = TestServer::on(Os::Windows);
        let roots = server.app.paths.roots().clone();
        let record = roots.state.join(RECORD);
        fs::write(&record, text).unwrap();
        let config =
            Config::from(|name| (name == "GAMECORE_TRUST_NETWORK").then(|| answer.to_owned()), "v1.2.3");
        let app = App::new(roots.clone(), config, platform::fake(&roots.data, Os::Windows));
        trust(&app, ssid);
        let calls = app.machine.fake.as_ref().unwrap().calls();
        (calls, fs::read_to_string(record).unwrap())
    }

    // spec 01 R24, spec 08 R83
    #[test]
    fn a_network_with_a_password_becomes_private_and_is_noted() {
        // As the installer of the Python edition writes it.
        let before = "\u{feff}{\n    \"configure-firewall\":  {\n                               \"rule\":  null\n    }\n}";
        let (calls, record) = after_a_join("1", "Invented Home", before);
        assert_eq!(calls, ["wifi: trust Invented Home"]);
        let record: Value = serde_json::from_str(&record).unwrap();
        assert_eq!(record, json!({"configure-firewall": {"rule": null, "network Invented Home": "Public"}}));
    }

    // spec 01 R24, spec 08 R83
    #[test]
    fn an_open_network_or_an_owner_who_did_not_say_yes_changes_nothing() {
        for (answer, ssid) in [("1", "Cafe: Free"), ("0", "Invented Home"), ("", "Invented Home")] {
            assert_eq!(after_a_join(answer, ssid, "{}"), (vec![], "{}".to_owned()), "{answer} {ssid}");
        }
    }

    // spec 01 R24
    #[test]
    fn an_unreadable_record_is_left_alone() {
        let (calls, record) = after_a_join("1", "Invented Home", "not a record");
        assert_eq!((calls.len(), record.as_str()), (1, "not a record"));
    }

    #[test]
    fn the_first_value_is_kept() {
        let noted = r#"{"configure-firewall": {"network Invented Home": "DomainAuthenticated"}}"#;
        let (_, record) = after_a_join("1", "Invented Home", noted);
        assert_eq!(
            serde_json::from_str::<Value>(&record).unwrap(),
            serde_json::from_str::<Value>(noted).unwrap()
        );
    }
}
