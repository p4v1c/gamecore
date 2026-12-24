//! Microsoft Defender Antivirus stops reading every file of every game as it opens, when the player said so.
//!
//! By Windows' own policies, and nothing else. While Tamper Protection is on Windows ignores the first one, and
//! only a person can switch that off: this step says so and works around nothing. The firewall stays on.
//!
//! `DisableAntiSpyware` is left out: Defender deletes it at the next start and turns itself on again (seen on
//! build 26300, event 5009).

use anyhow::Result;

use super::{
    plan_back, take_back,
    values::{self, Wanted, wanted},
};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Say, Step},
    windows::win32::{registry, wmi},
};

const POLICIES: [Wanted; 3] = [
    wanted(
        r"HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection",
        "DisableRealtimeMonitoring",
        1,
    ),
    // The day of the scheduled scan: 8 is "never". It would delete an emulator it takes for a threat.
    wanted(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender\Scan", "ScheduleDay", 8),
    // Windows Security asks for Defender back at every visit to the desktop.
    wanted(
        r"HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender Security Center\Notifications",
        "DisableNotifications",
        1,
    ),
];

/// A switch only a person can turn, by its page of Windows Security.
pub struct Lock {
    pub page: &'static str,
    then: &'static str,
    place: &'static str,
}

const TAMPER_PROTECTION: Lock = Lock {
    page: "threatsettings",
    then: "Microsoft Defender stays on",
    place: "Virus & threat protection > Manage settings > Tamper Protection",
};
const SMART_APP_CONTROL: Lock = Lock {
    page: "smartapp",
    then: "Windows may block GameCore and most emulators",
    place: "App & browser control > Smart App Control settings",
};

/// Those that are on. `is_off`: Defender is to go off, which Tamper Protection prevents.
pub fn locks(is_off: bool) -> Vec<Lock> {
    let mut locks = Vec::new();
    if is_off && is_tamper_protected() {
        locks.push(TAMPER_PROTECTION);
    }
    // On a new PC Windows tries it for a month, then may keep it.
    let smart = registry::read(
        r"HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy",
        "VerifiedAndReputablePolicyState",
    );
    if smart.ok().flatten().and_then(|state| state.number()).is_some_and(|state| state != 0) {
        locks.push(SMART_APP_CONTROL);
    }
    locks
}

/// `false` too where Defender does not run.
fn is_tamper_protected() -> bool {
    let asked =
        wmi::rows(r"root\Microsoft\Windows\Defender", "SELECT IsTamperProtected FROM MSFT_MpComputerStatus");
    asked.is_ok_and(|rows| rows.iter().any(|row| row.is("IsTamperProtected") == Some(true)))
}

impl Lock {
    fn text(&self) -> String {
        format!("ask you to switch this off by hand, or {}: Windows Security > {}", self.then, self.place)
    }
}

pub struct DefenderOff;

/// A PC that does other things keeps its antivirus.
fn goes_off(settings: &Settings) -> bool {
    settings.defender_off && settings.mode == Mode::Console
}

impl Step for DefenderOff {
    fn name(&self) -> &'static str {
        "turn-off-defender"
    }

    fn label(&self) -> &'static str {
        "Microsoft Defender"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let is_off = goes_off(settings);
        let mut changes = if is_off { values::plan(&POLICIES)? } else { plan_back(self, record) };
        changes.extend(locks(is_off).iter().map(Lock::text));
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let is_off = goes_off(settings);
        if is_off {
            values::set(self.name(), &POLICIES, record)?;
        } else {
            take_back(self, record, say)?;
        }
        for lock in locks(is_off) {
            say(Said::Warning(format!(
                "{} until you switch this off: Windows Security > {}",
                lock.then, lock.place
            )));
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        values::put_back(&POLICIES, noted)?;
        say(Said::Warning(format!(
            "Microsoft Defender comes back at the next restart. Switch on again what you switched off for GameCore: Windows Security > {}",
            TAMPER_PROTECTION.place
        )));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::settings;

    // spec 11 R39
    #[test]
    fn the_lock_is_told_and_only_official_policies_are_set() {
        assert!(TAMPER_PROTECTION.text().contains("Tamper Protection"));
        for policy in &POLICIES {
            assert!(policy.path.starts_with(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender"));
            assert_ne!(policy.name, "DisableAntiSpyware");
        }
        let mut settings = settings();
        assert!(goes_off(&settings));
        // A PC that does other things keeps its antivirus.
        settings.mode = Mode::Application;
        assert!(!goes_off(&settings));
    }
}
