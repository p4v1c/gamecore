//! Since Windows 11 24H2 a scan of Wi-Fi networks needs access to the location, and Windows asks in a box over
//! the interface, where button A answers "No": the list then stays empty for good. Only the policy settles it.

use anyhow::Result;

use super::values::to_note;
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
    windows::{system_version, win32::registry},
};

const SINCE_BUILD: u32 = 26_100;
const KEY: &str = r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy";
const NAME: &str = "LetAppsAccessLocation";

pub struct WifiLocation;

fn is_needed(build: u32) -> Result<bool> {
    Ok(build >= SINCE_BUILD && registry::read(KEY, NAME)? != Some(1.into()))
}

impl Step for WifiLocation {
    fn name(&self) -> &'static str {
        "set-wifi-location"
    }

    fn label(&self) -> &'static str {
        "List of the Wi-Fi networks"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(if is_needed(system_version::build()?)? {
            vec!["allow access to the location, or the list of Wi-Fi networks stays empty".to_owned()]
        } else {
            vec![]
        })
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        record.note(self.name(), NAME, to_note(registry::read(KEY, NAME)?))?;
        registry::write(KEY, NAME, &1.into())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        for (what, before) in super::noted(record, self.name()).into_iter().flatten() {
            match what.as_str() {
                NAME => registry::put_back(KEY, NAME, before)?,
                // Up to v0.1.10 of the Python edition: a key of Windows' own store.
                key if key.contains(':') => registry::put_back(key, "Value", before)?,
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R42
    #[test]
    fn before_24h2_the_location_is_left_alone() {
        assert!(!is_needed(22_631).unwrap());
    }
}
