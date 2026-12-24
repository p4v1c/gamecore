//! Right after the copy, on a PC that had GameCore: what starts it now names a program of the version before. An
//! install that is cut or refused later on would leave a console that signs in to a black screen.

use std::{fs, path::Path};

use anyhow::{Context, Result};

use super::{
    installed_app::InstalledApp,
    kiosk_shell::{KIOSK_SHELL, KioskShell, OURS, SHELL, is_ours, text_of},
    session_task::{SESSION, SessionTask},
    sign_in::WINLOGON,
};
use crate::{
    record::Record,
    release::{MANIFEST, VERSION},
    settings::Settings,
    system::{Say, Step},
    update::plan::{Phase, Plan},
    windows::{
        state_dir,
        win32::{registry, tasks},
    },
};

pub struct StartNewVersion;

/// Those that start GameCore on this PC already. They come again in their own place, for a PC that is new.
fn present() -> Result<Vec<Box<dyn Step>>> {
    let is_shell = |key, name| Ok::<_, anyhow::Error>(text_of(key, name)?.is_some_and(|it| is_ours(&it)));
    // The first is Explorer while somebody is at the desktop, and the second is what comes back then.
    let is_the_desktop = is_shell(WINLOGON, SHELL)? || is_shell(OURS, KIOSK_SHELL)?;
    let mut steps: Vec<Box<dyn Step>> = vec![Box::new(InstalledApp::default())];
    if is_the_desktop || tasks::definition(SESSION)?.is_some() {
        steps.push(Box::new(SessionTask));
    }
    if is_the_desktop {
        steps.push(Box::new(KioskShell));
    }
    Ok(steps)
}

impl Step for StartNewVersion {
    fn name(&self) -> &'static str {
        "start-new-version"
    }

    fn label(&self) -> &'static str {
        "Start of the new version"
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        for step in super::unless_refused(present(), vec![])? {
            if !step.plan(settings, record)?.is_empty() {
                return Ok(vec!["start the new version where the one before was started".to_owned()]);
            }
        }
        Ok(vec![])
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        forget_the_python_version(&state_dir(), &settings.root)?;
        for step in present()? {
            if !step.plan(settings, record)?.is_empty() {
                step.apply(settings, record, say)?;
            }
        }
        // The version before is gone from the disk already, and Windows writes this half a minute later.
        registry::flush(WINLOGON)
    }

    /// Its steps noted what they replaced, and undo it.
    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

/// `gamecore-setup rollback` would put it back under tasks and a shell that only start this edition. The rest of
/// it stays: Caddy is taken from there.
fn forget_the_python_version(state: &Path, root: &Path) -> Result<()> {
    let Some(plan) = Plan::read(state)?.filter(|plan| plan.phase == Phase::Done && plan.root == root) else {
        return Ok(());
    };
    let version = plan.previous().join(VERSION);
    if version.exists() && !plan.previous().join(MANIFEST).exists() {
        fs::remove_file(&version).with_context(|| version.display().to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::{
        steps::{caddy::WebAccess, curtain::Curtain},
        tests::{record_of, settings},
    };

    /// A copy that failed, or that a power cut undid, leaves the Python edition: its tasks still start it.
    // spec 11 R84
    #[test]
    fn nothing_is_made_to_start_a_program_that_is_not_there() {
        let place = tempfile::tempdir().unwrap();
        let mut settings = settings();
        settings.root = place.path().to_owned();
        let mut record = record_of(place.path(), "{}");
        let steps: [&dyn Step; 4] = [&SessionTask, &KioskShell, &WebAccess, &Curtain];
        for step in steps {
            let refusal = step.apply(&settings, &mut record, &|_| {}).unwrap_err().to_string();
            assert!(refusal.contains("is not there"), "{}: {refusal}", step.name());
        }
        assert!(record.is_empty());
        // Its way out in the settings of Windows too.
        std::fs::write(place.path().join(VERSION), "0.1.20").unwrap();
        assert!(InstalledApp::default().plan(&settings, &record).unwrap().is_empty());
    }

    // spec 11 R84
    #[test]
    fn the_python_version_that_was_replaced_is_no_way_back() {
        let place = tempfile::tempdir().unwrap();
        let (state, root) = (place.path().join("state"), place.path().join("GameCore"));
        fs::create_dir_all(state.join("update")).unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut plan = Plan::new(&root, 8765, "v2.0.0", [].into(), false).unwrap();
        fs::create_dir_all(plan.previous()).unwrap();
        let version = plan.previous().join(VERSION);
        let is_kept = |plan: &Plan| {
            fs::write(&version, "0.1.20").unwrap();
            plan.write(&state).unwrap();
            forget_the_python_version(&state, &root).unwrap();
            version.exists()
        };
        plan.phase = Phase::Swapping;
        assert!(is_kept(&plan), "a cut still needs it");
        plan.phase = Phase::Done;
        assert!(!is_kept(&plan));
        fs::write(plan.previous().join(MANIFEST), "{}").unwrap();
        assert!(is_kept(&plan));
    }
}
