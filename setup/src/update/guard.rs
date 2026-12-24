//! What a power cut leaves, put right before GameCore starts.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::{Os, crash_point, files};

use super::{
    folder,
    last::{Ending, Last},
    plan::{self, Phase, Plan},
    swap::{self, flush},
};
use crate::{lock::Lock, system::SystemSetup};

/// What the start-up job runs: a copy of the version before, out of the folder being replaced.
pub fn program(state: &Path, os: Os) -> PathBuf {
    folder(state).join(program_name(os))
}

/// The installer of the new version, out of that folder too.
pub fn next_program(state: &Path, os: Os) -> PathBuf {
    folder(state).join("next").join(program_name(os))
}

fn program_name(os: Os) -> &'static str {
    match os {
        Os::Linux => "gamecore-setup",
        Os::Windows => "gamecore-setup.exe",
    }
}

/// Puts a copy of this program in the state folder, where only an administrator writes.
pub fn keep_program(state: &Path, os: Os) -> Result<()> {
    let (running, kept) = (env::current_exe()?, program(state, os));
    // Windows does not replace a program that runs, and there is nothing to replace then.
    if running.canonicalize().ok() == kept.canonicalize().ok() { Ok(()) } else { copy(&running, &kept) }
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let beside = to.with_extension("new");
    let copied = fs::copy(from, &beside).and_then(|_| {
        fs::File::options().write(true).open(&beside)?.sync_all()?;
        files::replace_file(&beside, to)
    });
    copied.with_context(|| format!("{} -> {}", from.display(), to.display()))?;
    flush(to.parent().unwrap_or(Path::new("")));
    Ok(())
}

/// The start-up job. It starts nothing: the PC is on its way up, and starts what it has to.
pub fn guard(system: &dyn SystemSetup) -> Result<()> {
    let state = system.state_dir();
    // Held: the update is still at work, and this is not a start of the PC.
    let _lock = Lock::take(&state)?;
    repair(system, &state, true)?;
    // Also when a cut came after the last of the repair, and there is no plan any more.
    system.guard(false)
}

/// Ends what was cut, on one whole version. The caller holds the lock. With nothing cut it changes nothing.
///
/// Says nothing in `last-update.json`: the first half of the update that calls this would take the end of the
/// one before for its own, and delete the archive under it.
pub fn recover(system: &dyn SystemSetup, state: &Path) -> Result<()> {
    repair(system, state, false)
}

fn repair(system: &dyn SystemSetup, state: &Path, is_told: bool) -> Result<()> {
    let Some(plan) = Plan::read(state)? else {
        return Ok(());
    };
    let tell = |ending, detail: &str| {
        if is_told { Last::write(state, &plan.from, &plan.to, ending, detail) } else { Ok(()) }
    };
    let is_said =
        Last::read(state).is_some_and(|last| last.to == plan.to && last.result == Ending::Installed);
    let (ending, detail) = match plan.phase {
        Phase::Done if is_said => return finish(system, state, &plan),
        Phase::Done => (Ending::Installed, ""),
        Phase::Preparing => (Ending::Failed, "the PC was switched off before the update began"),
        Phase::Swapping => {
            if let Err(error) = swap::undo(&plan) {
                tell(Ending::Broken, &format!("{error:#}"))?;
                return Err(error);
            }
            crash_point("guard:undone");
            if let Err(error) = system.refresh(&plan.root) {
                // The next update brings them again; GameCore of the version before is whole.
                log::warn!("the services were not put back: {error:#}");
            }
            (Ending::RolledBack, "the PC was switched off during the update")
        }
    };
    tell(ending, detail)?;
    crash_point("guard:said");
    finish(system, state, &plan)
}

/// Nothing is left to repair: takes the job away and cleans up. The version before stays after an update that
/// worked, and its plan with it.
pub fn finish(system: &dyn SystemSetup, state: &Path, plan: &Plan) -> Result<()> {
    plan::remove(&plan.staging())?;
    plan::remove(&plan.failed())?;
    if plan.phase != Phase::Done {
        plan::remove(&plan.work())?;
        // Last: as long as it is there, a cut is repaired again.
        fs::remove_file(Plan::path(state)).context("the plan of the update stays")?;
    }
    crash_point("guard:clean");
    system.guard(false).context("the job that repairs a cut update stays")
}

/// GameCore leaves this PC, whatever state an update left it in.
pub fn forget(system: &dyn SystemSetup, state: &Path) -> Result<()> {
    system.guard(false).context("the job that repairs a cut update stays")?;
    match fs::remove_file(Plan::path(state)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(error).context("the plan of the update stays");
        }
        _ => {}
    }
    // Windows keeps the program that runs.
    let _ = plan::remove(&folder(state));
    Ok(())
}

#[cfg(test)]
mod tests;
