//! Xenia asks one question at its first start, about copying one's own games, in a box no pad can answer. It
//! then remembers in the registry that it asked: that is written before it does.

use crate::{
    App,
    foundation::{errors::Result, worker::Deadline},
    packs::{LaunchPlan, hooks::PackHooks},
};

/// `EmulatorFlagDisclaimerAcknowledged`. The other bits are Xenia's own.
const ASKED: u64 = 1;

pub struct Hooks;

impl PackHooks for Hooks {
    fn prepare(&self, app: &App, _plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let programs = &app.machine.programs;
        deadline.commit(|| programs.set_registry_flags(r"SOFTWARE\Xenia", "XEFLAGS", ASKED)).transpose()?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use platform::Os;

    use super::*;
    use crate::{
        emulators::testing::pretend_installed,
        packs::{
            Tile, launch_plan,
            testing::{catalog, id, shipped},
        },
    };

    #[test]
    fn its_question_counts_as_answered() {
        let server = shipped(Os::Windows);
        pretend_installed(&server.app, &id("xenia"));
        let tile: Tile =
            serde_json::from_value(serde_json::json!({"id": "xenia", "path": "/bin/x"})).unwrap();
        let plan = launch_plan(&server.app, &tile, Some("/games/a.iso".as_ref())).unwrap();
        Hooks.prepare(&server.app, &plan, &Deadline::after(Duration::from_secs(60))).unwrap();
        let calls = server.pc().calls();
        assert!(calls.iter().any(|call| call == r"programs: flags 1 of SOFTWARE\Xenia XEFLAGS"), "{calls:?}");
    }

    /// Xenia finds a profile by the name of its folder, and signs in the one its settings name: one digit
    /// apart, no game can save.
    #[test]
    fn the_profile_of_the_first_settings_is_the_one_that_signs_in() {
        let seed = catalog().join("xenia/seed/windows");
        let settings = fs::read_to_string(seed.join("xenia-canary.config.toml")).unwrap();
        let line = settings.lines().find(|line| line.starts_with("logged_profile_slot_0_xuid")).unwrap();
        let id = line.split('"').nth(1).unwrap();
        let account = seed.join("content").join(id).join("FFFE07D1/00010000").join(id).join("Account");
        assert_eq!(fs::metadata(account).unwrap().len(), 404, "it is encrypted, and one size only");
    }
}
