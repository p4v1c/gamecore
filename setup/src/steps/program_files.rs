//! GameCore itself, copied from the release this installer came with. The same moves as an update, so that an
//! install over another one, cut in the middle, ends on a whole version too.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use platform::files;

use crate::{
    record::Record,
    release,
    settings::Settings,
    system::{Say, Step, SystemSetup},
    update::{
        fetch::need_room,
        folder, guard,
        last::Last,
        plan::{self, Phase, Plan},
        swap,
    },
};

pub const PROGRAM_FILES: &str = "program-files";

pub struct ProgramFiles {
    pub system: Arc<dyn SystemSetup>,
    /// `None`: the installed one is running, to change something else.
    pub release: Option<PathBuf>,
}

impl Step for ProgramFiles {
    fn name(&self) -> &'static str {
        PROGRAM_FILES
    }

    fn label(&self) -> &'static str {
        "GameCore"
    }

    fn weight(&self) -> u32 {
        5
    }

    fn is_undone_last(&self) -> bool {
        true
    }

    // The Python editions noted other things than this one; the program is there all the same.
    fn is_recorded(&self, record: &Record) -> bool {
        record.setting("CodeRoot").is_some_and(|root| is_ours(Path::new(root)))
    }

    fn check(&self, settings: &Settings) -> Result<()> {
        if self.release.is_some() { refuse_a_folder_of_others(&settings.root) } else { Ok(()) }
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let Some(release) = &self.release else { return Ok(vec![]) };
        let version = release::version_in(release)?.context("the release has no version")?;
        Ok(vec![format!("copy GameCore {version} to {}", settings.root.display())])
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, _say: Say) -> Result<()> {
        let Some(release) = &self.release else { return Ok(()) };
        let (state, os) = (self.system.state_dir(), self.system.facts().os);
        fs::create_dir_all(folder(&state))?;
        let manifest = release::check(release, os, None)?;
        let is_new_folder = !settings.root.exists();
        fs::create_dir_all(settings.root.join(plan::WORK))
            .with_context(|| settings.root.display().to_string())?;
        if is_new_folder {
            self.system.protect(&settings.root)?;
        }
        self.system.protect(&settings.root.join(plan::WORK))?;

        let mut plan = Plan::new(&settings.root, settings.port, &manifest.version, manifest.entries, false)?;
        plan::remove(&plan.staging())?;
        // Twice, as for an update.
        let copied = size_of(release)
            .and_then(|size| need_room(&plan.work(), size.saturating_mul(2)))
            .and_then(|()| copy_tree(release, &plan.staging()));
        if let Err(error) = copied {
            // Hundreds of MB, on what may be a full disk.
            let _ = plan::remove(&plan.staging());
            return Err(error);
        }
        plan.write(&state)?;
        swap::clear_the_way(&plan)?;
        guard::keep_program(&state, os)?;
        self.system.guard(true)?;
        plan.phase = Phase::Swapping;
        plan.write(&state)?;
        if let Err(error) = swap::swap(&plan) {
            swap::undo(&plan)?;
            guard::finish(&*self.system, &state, &plan)?;
            return Err(error);
        }
        plan.phase = Phase::Done;
        plan.write(&state)?;
        // How an update of the version before ended is no news any more.
        let _ = fs::remove_file(Last::path(&state));
        guard::finish(&*self.system, &state, &plan)
    }

    /// What the releases put there, and the folder when nothing else is in it.
    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let root =
            PathBuf::from(record.setting("CodeRoot").context("the record does not say where GameCore is")?);
        self.system.leave(&root)?;
        plan::remove(&root.join(plan::WORK))?;
        let mut entries = release::entries_in(&root)?;
        // A swap that was cut may have lost the files that name them.
        if let Ok(Some(plan)) = Plan::read(&self.system.state_dir())
            && plan.phase == Phase::Swapping
            && plan.root == root
        {
            entries.extend(plan.every_entry().into_iter().cloned());
        }
        let mut entries: Vec<_> = entries.into_iter().collect();
        // Last: without them, a second try would not know what to delete.
        entries.sort_by_key(|name| {
            // `bin`: what the settings of Windows start to uninstall again.
            ["bin", release::MANIFEST, release::VERSION]
                .iter()
                .position(|last| last == name)
                .map(|at| at + 1)
                .unwrap_or(0)
        });
        for name in entries {
            let path = root.join(name);
            if files::is_link(&path) || path.is_file() {
                fs::remove_file(&path).with_context(|| path.display().to_string())?;
            } else if let Err(error) = plan::remove(&path)
                && !is_empty(&path)
            {
                // Windows keeps a folder a terminal stands in, once all that was in it is gone.
                return Err(error);
            }
        }
        let _ = fs::remove_dir(&root);
        Ok(())
    }
}

/// A version is there, or what a cut update left of one.
fn is_ours(root: &Path) -> bool {
    matches!(release::version_in(root), Ok(Some(_))) || root.join(plan::WORK).is_dir()
}

fn size_of(folder: &Path) -> Result<u64> {
    let mut total = 0_u64;
    for entry in fs::read_dir(folder).with_context(|| folder.display().to_string())? {
        let entry = entry?;
        let found = entry.metadata()?;
        total = total.saturating_add(if found.is_dir() { size_of(&entry.path())? } else { found.len() });
    }
    Ok(total)
}

/// Folders in it at most. `false`: a file, or a folder nobody can read.
fn is_empty(folder: &Path) -> bool {
    let is_empty_too =
        |entry: std::io::Result<fs::DirEntry>| entry.is_ok_and(|entry| is_empty(&entry.path()));
    fs::read_dir(folder).is_ok_and(|mut entries| entries.all(is_empty_too))
}

/// `D:\Games` typed by mistake: its `docs` and its `bin` would be taken for ours.
fn refuse_a_folder_of_others(root: &Path) -> Result<()> {
    if is_ours(root) || !root.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(root).with_context(|| root.display().to_string())? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if release::is_entry_name(&name) && !is_empty(&root.join(&name)) {
            bail!("{} holds other files ({name}): choose an empty folder for the program", root.display());
        }
    }
    Ok(())
}

/// A failed copy is fatal, and names its file.
pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).with_context(|| to.display().to_string())?;
    for entry in fs::read_dir(from).with_context(|| from.display().to_string())? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            bail!("{} is a link: no release holds one", source.display());
        }
        if kind.is_dir() {
            copy_tree(&source, &target)?;
            continue;
        }
        let copied = fs::copy(&source, &target)
            .and_then(|_| fs::File::options().write(true).open(&target)?.sync_all());
        copied.with_context(|| format!("{} -> {}", source.display(), target.display()))?;
    }
    swap::flush(to);
    Ok(())
}
