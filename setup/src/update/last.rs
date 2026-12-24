//! `last-update.json`: how the last update ended, for the server to say on the TV.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use platform::files;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ending {
    Installed,
    /// Nothing was replaced.
    Failed,
    /// The new version was in place, did not work, and the one before is back.
    RolledBack,
    /// Neither is whole: only the installer can repair this PC.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub from: String,
    pub to: String,
    pub result: Ending,
    pub detail: String,
    /// Local time.
    pub finished: String,
}

impl Last {
    pub fn path(state: &Path) -> PathBuf {
        super::folder(state).join("last-update.json")
    }

    pub fn read(state: &Path) -> Option<Self> {
        serde_json::from_slice(&files::read_shared(&Self::path(state)).ok()?).ok()
    }

    pub fn write(state: &Path, from: &str, to: &str, result: Ending, detail: &str) -> Result<()> {
        let last = Self {
            from: from.to_owned(),
            to: to.to_owned(),
            result,
            detail: detail.to_owned(),
            finished: now(),
        };
        let path = Self::path(state);
        files::write_atomically(&path, &serde_json::to_vec_pretty(&last)?)
            .with_context(|| path.display().to_string())
    }
}

/// `2026-12-24T03:46:00`, local.
pub fn now() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}
