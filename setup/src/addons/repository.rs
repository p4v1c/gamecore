//! The folder of the addons repository: fetched whole, replaced as the program folder is.

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use platform::Os;
use serde_json::{Map, Value};

use super::registry::read_object;
use crate::{
    archive, download,
    steps::copy_tree,
    system::{Said, Say},
    update::{
        plan::{self, Phase, Plan},
        swap,
    },
};

const MAX_BYTES: u64 = 200 * 1024 * 1024;

pub struct Repository {
    os: Os,
    folder: PathBuf,
}

fn default_url(os: Os) -> &'static str {
    match os {
        Os::Linux => "https://codeload.github.com/p4v1c/gamecore-addons/tar.gz/refs/heads/main",
        Os::Windows => "https://codeload.github.com/p4v1c/gamecore-addons-windows/zip/refs/heads/main",
    }
}

/// The repository then comes from `PAYLOAD_DIR`.
pub fn is_offline() -> bool {
    env::var("OFFLINE").is_ok_and(|value| value == "1")
}

impl Repository {
    pub fn find(os: Os, data: &Path) -> Self {
        /// Of the installs from before the player's folder: services point into it.
        const FORMER: &str = "/opt/gamecore-addons";
        let given = env::var_os("GCA_REPO_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
        let former =
            || Some(PathBuf::from(FORMER)).filter(|path| os == Os::Linux && path.join("addons").is_dir());
        Self::at(os, given.or_else(former).unwrap_or_else(|| data.join("addons/_repo")))
    }

    pub fn at(os: Os, folder: PathBuf) -> Self {
        Self { os, folder }
    }

    pub fn path(&self) -> &Path {
        &self.folder
    }

    pub fn addon(&self, name: &str) -> PathBuf {
        self.folder.join("addons").join(name)
    }

    /// Every `addon.json`, by folder name. Those that begin with `_` are not addons.
    pub fn manifests(&self) -> Vec<(PathBuf, Result<Map<String, Value>>)> {
        let Ok(entries) = fs::read_dir(self.folder.join("addons")) else { return vec![] };
        let mut paths: Vec<_> = entries
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('_'))
            .map(|entry| entry.path().join("addon.json"))
            .filter(|path| path.is_file())
            .collect();
        paths.sort();
        paths
            .into_iter()
            .map(|path| (path.clone(), read_object(&path).map(Option::unwrap_or_default)))
            .collect()
    }

    /// What a cut in the middle of `replace` took out and nothing took the place of: it may be the only copy.
    pub fn put_back_what_was_cut(&self) -> Result<()> {
        let Ok(kept) = fs::read_dir(self.folder.join(plan::WORK).join("previous")) else { return Ok(()) };
        for entry in kept {
            let entry = entry?;
            let here = self.folder.join(entry.file_name());
            if here.symlink_metadata().is_err() {
                fs::rename(entry.path(), &here).with_context(|| here.display().to_string())?;
            }
        }
        Ok(())
    }

    pub fn is_there(&self) -> Result<bool> {
        self.put_back_what_was_cut()?;
        Ok(self.folder.join("addons").is_dir())
    }

    pub fn ensure(&self, say: Say) -> Result<()> {
        if self.is_there()? { Ok(()) } else { self.fetch(say) }
    }

    /// Puts a fresh copy in place. What runs from the present one must be stopped first; when this fails, the
    /// present one is still there.
    pub fn fetch(&self, say: Say) -> Result<()> {
        self.replace(&|staging| self.stage(staging, say), say)
    }

    /// `stage` fills the folder that takes the place of the present one.
    pub fn replace(&self, stage: &dyn Fn(&Path) -> Result<()>, say: Say) -> Result<()> {
        self.put_back_what_was_cut()?;
        let mut plan = Plan {
            root: self.folder.clone(),
            port: 0,
            from: String::new(),
            to: String::new(),
            phase: Phase::Swapping,
            old_entries: BTreeSet::new(),
            new_entries: BTreeSet::new(),
            was_open: false,
        };
        let swapped = empty(&plan.staging()).and_then(|()| stage(&plan.staging())).and_then(|()| {
            for entry in fs::read_dir(plan.staging())? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if self.folder.join(&name).exists() {
                    plan.old_entries.insert(name.clone());
                }
                plan.new_entries.insert(name);
            }
            swap::clear_the_way(&plan)?;
            swap::swap(&plan).inspect_err(|_| {
                if let Err(error) = swap::undo(&plan) {
                    say(Said::Warning(format!("{error:#}")));
                }
            })
        });
        let _ = plan::remove(&plan.work());
        swapped.context("the addons repository was not replaced")
    }

    fn stage(&self, staging: &Path, say: Say) -> Result<()> {
        if is_offline() {
            let payload =
                PathBuf::from(env::var_os("PAYLOAD_DIR").unwrap_or_default()).join("gamecore-addons");
            if !payload.join("addons").is_dir() {
                bail!("offline: there is no gamecore-addons folder in PAYLOAD_DIR");
            }
            say(Said::Line(format!("Offline: copying the addons repository from {}", payload.display())));
            return copy_tree(&payload, staging);
        }
        let url = env::var("GCA_REPO_URL").ok().filter(|url| !url.is_empty());
        self.download(&url.unwrap_or_else(|| default_url(self.os).to_owned()), staging, say)
    }

    pub fn download(&self, url: &str, staging: &Path, say: Say) -> Result<()> {
        say(Said::Line(format!("Downloading {url}")));
        let archive = staging.with_file_name(match self.os {
            Os::Linux => "addons.tar.gz",
            Os::Windows => "addons.zip",
        });
        download::to_file(url, &archive, MAX_BYTES, say)?;
        archive::unpack(&archive, staging, 1, MAX_BYTES * 4)?;
        if !staging.join("addons").is_dir() {
            bail!("the archive has no addons folder");
        }
        Ok(())
    }
}

fn empty(folder: &Path) -> Result<()> {
    plan::remove(folder)?;
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())
}
