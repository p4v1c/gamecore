//! A start, and an evening, where Windows shows nothing of its own, as near as Home and Pro allow. Updates,
//! error reports and Defender go on: only what they draw over a game goes.

use anyhow::Result;

use super::{
    boot_store, plan_back, take_back,
    values::{self, Wanted, wanted},
};
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

const SYSTEM: &str = r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const UPDATE: &str = r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
const BOOT_LOGO: &str = "bootuxdisabled";

const POLICIES: [Wanted; 13] = [
    wanted(SYSTEM, "EnableFirstLogonAnimation", 0),
    wanted(SYSTEM, "DisableStatusMessages", 1),
    wanted(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "DisableLogonBackgroundImage", 1),
    wanted(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\Personalization", "NoLockScreen", 1),
    // After an update Windows signs in by itself, then locks: ours does not lock.
    wanted(SYSTEM, "DisableAutomaticRestartSignOn", 1),
    // They install as before; Windows restarts for them from 02:00 to 08:00 only...
    wanted(UPDATE, "SetActiveHours", 1),
    wanted(UPDATE, "ActiveHoursStart", 8),
    wanted(UPDATE, "ActiveHoursEnd", 2),
    // ...and does not ask for it over a game. 2: no word at all, that of the restart included.
    wanted(UPDATE, "SetUpdateNotificationLevel", 1),
    wanted(UPDATE, "UpdateNotificationLevel", 2),
    // "Choose privacy settings for your device", over the whole screen, after some updates.
    wanted(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE", "DisablePrivacyExperience", 1),
    // An emulator that crashes leaves its report, and no box on the TV.
    wanted(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting", "DontShowUI", 1),
    // 2: the box Windows draws itself, for a missing DLL, goes to the journal of events.
    wanted(r"HKLM:\SYSTEM\CurrentControlSet\Control\Windows", "ErrorMode", 2),
];

pub struct BootScreens;

impl Step for BootScreens {
    fn name(&self) -> &'static str {
        "configure-boot-visuals"
    }

    fn label(&self) -> &'static str {
        "Quiet start"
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
        if !boot_store::is_on(
            super::unless_refused(boot_store::read(boot_store::RUNNING_ONE), None)?.as_deref(),
        ) {
            changes.push("hide the logo of Windows at the start".to_owned());
        }
        changes.extend(values::plan(&POLICIES)?);
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        if !settings.quiet_boot {
            return take_back(self, record, say);
        }
        let logo = boot_store::read(boot_store::RUNNING_ONE)?;
        if !boot_store::is_on(logo.as_deref()) {
            record.note(self.name(), BOOT_LOGO, logo)?;
            boot_store::hide(boot_store::RUNNING_ONE)?;
        }
        values::set(self.name(), &POLICIES, record)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        if let Some(before) = noted.get(BOOT_LOGO) {
            boot_store::put_back(boot_store::RUNNING_ONE, before)?;
        }
        values::put_back(&POLICIES, noted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R40
    #[test]
    fn nothing_that_protects_the_pc_is_switched_off() {
        for policy in &POLICIES {
            for never in ["NoAutoUpdate", "DisableWindowsUpdateAccess", "Disabled", "DisableAntiSpyware"] {
                assert_ne!(policy.name, never);
            }
            assert!(!policy.path.contains("Windows Defender"), "{}", policy.path);
        }
    }
}
