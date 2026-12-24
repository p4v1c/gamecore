//! `bootuxdisabled` of the boot store: no logo and no spinner of Windows. `bcdedit` answers administrators only.

use anyhow::Result;
use serde_json::Value;

use super::{SOON, tool};

pub const RUNNING_ONE: &str = "{current}";
pub const EVERY_ONE: &str = "{globalsettings}";

/// As `bcdedit` prints it: in the language of the PC. `None`: not set.
pub fn read(entry: &str) -> Result<Option<String>> {
    Ok(value_in(&tool("bcdedit.exe", &["/enum", entry], SOON)?))
}

fn value_in(listing: &str) -> Option<String> {
    let mut lines = listing.lines().map(str::split_whitespace);
    lines.find_map(|mut words| (words.next()? == "bootuxdisabled").then(|| words.next())?).map(str::to_owned)
}

/// Yes in English, French, German, Spanish, Italian and Portuguese. The accent of the fourth and the fifth is
/// lost in the code page of a console.
pub fn is_on(value: Option<&str>) -> bool {
    let value = value.unwrap_or_default().to_lowercase();
    ["yes", "on", "true", "1", "oui", "ja", "sim"].contains(&value.as_str())
        || (value.starts_with('s') && value.chars().count() == 2)
}

pub fn hide(entry: &str) -> Result<()> {
    tool("bcdedit.exe", &["/set", entry, "bootuxdisabled", "on"], SOON).map(drop)
}

pub fn put_back(entry: &str, before: &Value) -> Result<()> {
    let Some(before) = before.as_str() else {
        // Somebody may have removed it since.
        return if read(entry)?.is_some() {
            tool("bcdedit.exe", &["/deletevalue", entry, "bootuxdisabled"], SOON).map(drop)
        } else {
            Ok(())
        };
    };
    let value = if is_on(Some(before)) { "on" } else { "off" };
    tool("bcdedit.exe", &["/set", entry, "bootuxdisabled", value], SOON).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R41
    #[test]
    fn yes_is_understood_in_the_language_of_the_pc() {
        let french = "Chargeur de d\u{e9}marrage Windows\r\n-----\r\nidentificateur          {current}\r\nbootuxdisabled          Oui\r\nbootmenupolicy          Standard\r\n";
        assert_eq!(value_in(french).as_deref(), Some("Oui"));
        for yes in ["Yes", "Oui", "Ja", "S\u{ed}", "S\u{fffd}", "Sim", "on"] {
            assert!(is_on(Some(yes)), "{yes}");
        }
        for no in [Some("No"), Some("Non"), Some("Nein"), None] {
            assert!(!is_on(no));
        }
        assert_eq!(value_in("identifier  {current}\n"), None);
    }
}
