//! "Custom Logon" and "Unbranded Boot" of Windows, on the editions that have them: Enterprise, Education and IoT
//! Enterprise. They hide the welcome screen and the logo for good. On Home and Pro nothing changes.

use anyhow::Result;

use super::{
    boot_store, plan_back, take_back,
    values::{self, Wanted, wanted},
    windows_parts,
};
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
    windows::system_version,
};

const EDITIONS: [&str; 3] = ["Enterprise", "Education", "IoTEnterprise"];
const PARENT: &str = "Client-DeviceLockdown";
const LOGON: &str = "Client-EmbeddedLogon";
const BOOT: &str = "Client-EmbeddedBootExp";
const LOGON_KEY: &str = r"HKLM:\SOFTWARE\Microsoft\Windows Embedded\EmbeddedLogon";
const LOGON_VALUES: [Wanted; 4] = [
    wanted(LOGON_KEY, "HideAutoLogonUI", 1),
    wanted(LOGON_KEY, "HideFirstLogonAnimation", 1),
    // 0x1: no Power, Language and Ease of Access buttons. 0x20: no "this app prevents shutdown". Switch user
    // stays (0x10), as a way out of Ctrl+Alt+Del.
    wanted(LOGON_KEY, "BrandingNeutral", 0x21),
    wanted(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI", "AnimationDisabled", 1),
];
const BOOT_LOGO: &str = "globalsettings:bootuxdisabled";

pub struct DeviceLockdown;

fn has_it(edition: &str) -> bool {
    EDITIONS.iter().any(|known| edition.starts_with(known))
}

/// The parts this PC has, with their state: none on Home and Pro.
fn parts() -> Result<Vec<(&'static str, String)>> {
    if !has_it(&system_version::edition()?) {
        return Ok(vec![]);
    }
    let mut parts = Vec::new();
    for name in [PARENT, LOGON, BOOT] {
        if let Some(state) = windows_parts::feature(name)? {
            parts.push((name, state));
        }
    }
    // The parent alone does nothing.
    if parts.iter().all(|(name, _)| *name == PARENT) {
        parts.clear();
    }
    Ok(parts)
}

impl Step for DeviceLockdown {
    fn name(&self) -> &'static str {
        "enable-device-lockdown"
    }

    fn label(&self) -> &'static str {
        "Screens of Windows Enterprise"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !settings.quiet_boot {
            return Ok(plan_back(self, record));
        }
        let mut changes = Vec::new();
        for (name, state) in super::unless_refused(parts(), vec![])? {
            if !windows_parts::is_on(&state) {
                changes.push(format!("switch on the part of Windows {name}, from the next restart"));
            }
            if name == LOGON {
                changes.extend(values::plan(&LOGON_VALUES)?);
            }
            if name == BOOT && !boot_store::is_on(boot_store::read(boot_store::EVERY_ONE)?.as_deref()) {
                changes.push("hide the logo of Windows for every start".to_owned());
            }
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        if !settings.quiet_boot {
            return take_back(self, record, say);
        }
        for (name, state) in parts()? {
            if !windows_parts::is_on(&state) {
                record.note(self.name(), &format!("feature:{name}"), state)?;
                windows_parts::enable_feature(name)?;
                say(Said::Line(format!("Restart the PC to finish {name}")));
            }
            if name == LOGON {
                values::set(self.name(), &LOGON_VALUES, record)?;
            }
            if name == BOOT {
                let logo = boot_store::read(boot_store::EVERY_ONE)?;
                if !boot_store::is_on(logo.as_deref()) {
                    record.note(self.name(), BOOT_LOGO, logo)?;
                    boot_store::hide(boot_store::EVERY_ONE)?;
                }
            }
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        if let Some(before) = noted.get(BOOT_LOGO) {
            boot_store::put_back(boot_store::EVERY_ONE, before)?;
        }
        values::put_back(&LOGON_VALUES, noted)?;
        for name in to_switch_off(|key| noted.contains_key(key)) {
            windows_parts::disable_feature(name)?;
            say(Said::Line(format!("Restart the PC to finish removing {name}")));
        }
        Ok(())
    }
}

/// Ours only, and the parent after those that need it.
fn to_switch_off(is_noted: impl Fn(&str) -> bool) -> Vec<&'static str> {
    [BOOT, LOGON, PARENT].into_iter().filter(|name| is_noted(&format!("feature:{name}"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R43
    #[test]
    fn only_the_editions_that_have_them_and_only_ours_goes() {
        assert!(has_it("IoTEnterpriseS") && has_it("Enterprise") && has_it("Education"));
        assert!(!has_it("Professional") && !has_it("Core") && !has_it(""));
        assert_eq!(to_switch_off(|_| true), [BOOT, LOGON, PARENT]);
        assert_eq!(to_switch_off(|key| key.ends_with(LOGON)), [LOGON]);
    }
}
