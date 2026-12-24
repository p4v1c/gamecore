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
        folder, guard,
        plan::{self, Phase, Plan},
        swap,
    },
};

pub struct ProgramFiles {
    pub system: Arc<dyn SystemSetup>,
    /// `None`: the installed one is running, to change something else.
    pub release: Option<PathBuf>,
}

impl Step for ProgramFiles {
    fn name(&self) -> &'static str {
        "program-files"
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
        record
            .setting("CodeRoot")
            .is_some_and(|root| matches!(release::version_in(Path::new(root)), Ok(Some(_))))
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let Some(release) = &self.release else { return Ok(vec![]) };
        refuse_a_folder_of_others(&settings.root)?;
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
        copy_tree(release, &plan.staging())?;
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
        guard::finish(&*self.system, &state, &plan)
    }

    /// What the releases put there, and the folder when nothing else is in it.
    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let root =
            PathBuf::from(record.setting("CodeRoot").context("the record does not say where GameCore is")?);
        plan::remove(&root.join(plan::WORK))?;
        let mut entries: Vec<_> = release::entries_in(&root)?.into_iter().collect();
        // Last: without them, a second try would not know what to delete.
        entries.sort_by_key(|name| {
            [release::MANIFEST, release::VERSION]
                .iter()
                .position(|last| last == name)
                .map(|at| at + 1)
                .unwrap_or(0)
        });
        for name in entries {
            let path = root.join(name);
            if files::is_link(&path) || path.is_file() {
                fs::remove_file(&path).with_context(|| path.display().to_string())?;
            } else {
                plan::remove(&path)?;
            }
        }
        let _ = fs::remove_dir(&root);
        let _ = fs::remove_dir_all(folder(&self.system.state_dir()));
        Ok(())
    }
}

/// `D:\Games` typed by mistake: its `docs` and its `bin` would be taken for ours.
fn refuse_a_folder_of_others(root: &Path) -> Result<()> {
    if release::version_in(root)?.is_some() || !root.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(root).with_context(|| root.display().to_string())? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if release::is_entry_name(&name) {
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
