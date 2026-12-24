//! Native ports: a script in a ROM folder that is a game of its own. Spec 02 §1.7, §5.

use std::{
    ffi::OsString,
    fs::File,
    path::{Path, PathBuf},
};

use crate::{EnvChange, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortPermission {
    Allowed,
    NotAllowed,
    /// Windows: allowed only when this SHA-256 is in the owner's list.
    IfListed([u8; 32]),
}

/// A script nobody can change while this value lives. Linux holds nothing.
#[derive(Debug)]
pub struct HeldScript {
    pub text: Vec<u8>,
    pub sha256: [u8; 32],
    pub file: Option<File>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: EnvChange,
}

pub trait Ports: Send + Sync {
    /// `.sh` or `.cmd`.
    fn suffix(&self) -> &'static str;
    /// Whether this file runs only with a permission: `.cmd` and `.lnk` on Windows, nothing on Linux.
    fn needs_permission(&self, file: &Path) -> bool;
    fn permission(&self, script: &Path) -> Result<PortPermission>;
    fn hold(&self, script: &Path) -> Result<HeldScript>;
    /// The text of a comment line, `None` for a line that is not one.
    fn comment<'a>(&self, line: &'a str) -> Option<&'a str>;
    /// A folder as a header writes it: `~`, `@HOME@`, and on Windows `%APPDATA%` and `%LOCALAPPDATA%`.
    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf;
    /// `saves` becomes `GAMECORE_SAVES_DIR`.
    fn command(&self, script: &Path, saves: Option<&Path>) -> PortCommand;
}
