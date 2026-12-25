//! What `gamecore session <pack>` asks of the system. It stands in the place of a program, in a process of its
//! own: it follows what that program starts, and brings in what was already running.

use std::path::{Path, PathBuf};

use crate::Result;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub parent: u32,
    /// Grows with the time it was started, 0 when the system will not say. Only to compare two of them.
    pub born: u64,
    /// Of its file, in lower case.
    pub name: String,
    /// Empty when the system will not say. Linux: always.
    pub path: PathBuf,
    /// Linux only.
    pub args: Vec<String>,
}

/// Copies of the pads as Xbox ones. They live as long as this does.
pub struct PadMirror {
    /// Vendor and product of the pads that were copied: the game must not see them too.
    pub hidden: Vec<(u16, u16)>,
    pub running: Box<dyn Send>,
}

pub trait SessionTools: Send + Sync {
    /// Those of the player on Linux, everybody's on Windows.
    fn every_process(&self) -> Vec<Running>;
    /// Those of the game this very program is a part of, itself too. Linux: none, the group is enough there.
    fn own_processes(&self) -> Vec<Running>;
    /// Makes these a part of that game, so that freezing and ending reach them. Gives those that joined.
    fn adopt(&self, pids: &[u32]) -> Vec<u32>;
    fn end(&self, pid: u32);
    /// What a double-click on a file or an address does. Never with a box of the system, which no pad closes.
    fn open(&self, target: &Path) -> Result<()>;
    /// `None`: this system needs none.
    fn mirror_pads(&self) -> Result<Option<PadMirror>>;
}
