//! The moves themselves: one rename for each entry of the release, never a copy.
//!
//! The program folder itself is never renamed. In old installs it holds the player's games; it may be the
//! working folder of an open program; and a second way of doing it would be a second set of cuts to prove.

use std::{
    fs::{self, File},
    path::Path,
};

use anyhow::{Context, Result, bail};
use platform::{crash_point, files};

use super::plan::{self, Phase, Plan};

/// Makes room for what this update takes out. The version kept by the last update goes here.
///
/// Must be over before the phase is `Swapping`: a return trusts what it finds in `previous`.
pub fn clear_the_way(plan: &Plan) -> Result<()> {
    for folder in [plan.previous(), plan.failed()] {
        plan::remove(&folder)?;
        fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    }
    crash_point("swap:cleared");
    Ok(())
}

/// Puts the new version in place. The plan on the disk says `Swapping`.
pub fn swap(plan: &Plan) -> Result<()> {
    if plan.phase != Phase::Swapping {
        bail!("the plan must say that the swap has begun before anything moves");
    }
    let (staging, previous) = (plan.staging(), plan.previous());
    for name in plan.every_entry() {
        if plan.old_entries.contains(name) {
            crash_point(&format!("swap:before {name}"));
            rename(&plan.root.join(name), &previous.join(name))?;
            crash_point(&format!("swap:without {name}"));
        }
        if plan.new_entries.contains(name) {
            rename(&staging.join(name), &plan.root.join(name))?;
            crash_point(&format!("swap:after {name}"));
        }
    }
    Ok(())
}

/// Puts the version before back, from wherever the swap or an earlier return was cut. Asked twice, it changes
/// nothing the second time.
///
/// # Errors
/// An entry that cannot be moved, or that is in neither place. The others are back all the same.
pub fn undo(plan: &Plan) -> Result<()> {
    let failed = plan.failed();
    fs::create_dir_all(&failed).with_context(|| failed.display().to_string())?;
    let entries = plan.every_entry().into_iter();
    let faults: Vec<_> =
        entries.filter_map(|name| put_back(plan, name).err()).map(|error| format!("{error:#}")).collect();
    if faults.is_empty() { Ok(()) } else { bail!("{}", faults.join("; ")) }
}

fn put_back(plan: &Plan, name: &str) -> Result<()> {
    let (here, before) = (plan.root.join(name), plan.previous().join(name));
    if plan.old_entries.contains(name) && !exists(&before) {
        // Not taken out: what is here is the version before.
        return if exists(&here) { Ok(()) } else { bail!("{name} is missing from both versions") };
    }
    if exists(&here) {
        rename(&here, &plan.failed().join(name))?;
        crash_point(&format!("undo:without {name}"));
    }
    if exists(&before) {
        rename(&before, &here)?;
        crash_point(&format!("undo:after {name}"));
    }
    Ok(())
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    files::replace_file(from, to).with_context(|| format!("{} -> {}", from.display(), to.display()))?;
    for folder in [from.parent(), to.parent()].into_iter().flatten() {
        flush(folder);
    }
    Ok(())
}

/// Linux may write two renames in any order until their folders are flushed. Windows has a journal, and
/// refuses to open a folder this way.
pub(crate) fn flush(folder: &Path) {
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
}
