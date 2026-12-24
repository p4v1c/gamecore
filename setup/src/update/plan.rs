//! `plan.json`: what is being replaced and how far it went. The only thing the guard has after a power cut.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use platform::files;
use serde::{Deserialize, Serialize};

use crate::release::{self, VERSION};

/// Inside the program folder: the same disk, so that every move is a rename.
pub const WORK: &str = ".update";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Nothing has moved: what is there is the version before.
    Preparing,
    /// Entries of both versions may be in place.
    Swapping,
    /// The new version is in place and answered: there is no way back but to ask for it.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub root: PathBuf,
    pub port: u16,
    /// Empty for a first install.
    pub from: String,
    pub to: String,
    pub phase: Phase,
    /// What the version before has in the program folder, and what the new one replaces there.
    pub old_entries: BTreeSet<String>,
    /// Names at the top of the new version.
    pub new_entries: BTreeSet<String>,
    /// Whether GameCore must be running at the end.
    pub was_open: bool,
}

impl Plan {
    /// Looks at the program folder. Everything in it that belongs to no version is not in the plan, and
    /// nothing moves what is not in the plan: that is how the player's files survive when they are there.
    pub fn new(
        root: &Path,
        port: u16,
        to: &str,
        new_entries: BTreeSet<String>,
        was_open: bool,
    ) -> Result<Self> {
        let is_there = |name: &String| root.join(name).symlink_metadata().is_ok();
        let old_entries = release::entries_in(root)?.into_iter().chain(new_entries.iter().cloned());
        Ok(Self {
            root: root.to_owned(),
            port,
            from: release::version_in(root)?.unwrap_or_default(),
            to: to.to_owned(),
            phase: Phase::Preparing,
            old_entries: old_entries.filter(is_there).collect(),
            new_entries,
            was_open,
        })
    }

    pub fn path(state: &Path) -> PathBuf {
        super::folder(state).join("plan.json")
    }

    /// `None`: no update was ever started here.
    ///
    /// # Errors
    /// One nobody can read. Without it nothing can be undone, and nothing may be started over it.
    pub fn read(state: &Path) -> Result<Option<Self>> {
        let path = Self::path(state);
        let bytes = match files::read_shared(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes.with_context(|| path.display().to_string())?,
        };
        let plan: Self =
            serde_json::from_slice(&bytes).with_context(|| format!("{} is broken", path.display()))?;
        if !plan.root.is_absolute() || plan.every_entry().iter().any(|name| !release::is_entry_name(name)) {
            bail!("{} names a place outside the program folder", path.display());
        }
        Ok(Some(plan))
    }

    pub fn write(&self, state: &Path) -> Result<()> {
        let path = Self::path(state);
        files::write_atomically(&path, &serde_json::to_vec_pretty(self)?)
            .with_context(|| path.display().to_string())
    }

    pub fn work(&self) -> PathBuf {
        self.root.join(WORK)
    }

    /// The new version until it is in place.
    pub fn staging(&self) -> PathBuf {
        self.work().join("new")
    }

    /// The version before, kept until the next update.
    pub fn previous(&self) -> PathBuf {
        self.work().join("previous")
    }

    /// Where what is taken out by a return goes.
    pub fn failed(&self) -> PathBuf {
        self.work().join("failed")
    }

    /// Every name that may move. `VERSION` last, so that it never names a version that is not whole.
    pub fn every_entry(&self) -> Vec<&String> {
        let mut all: Vec<_> = self.old_entries.union(&self.new_entries).collect();
        all.sort_by_key(|name| *name == VERSION);
        all
    }
}

/// Deletes a folder of ours. A link in its place is removed and never followed.
pub fn remove(folder: &Path) -> Result<()> {
    let removed = if files::is_link(folder) { files::unlink_dir(folder) } else { fs::remove_dir_all(folder) };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("{} cannot be deleted", folder.display()))
        }
        _ => Ok(()),
    }
}
