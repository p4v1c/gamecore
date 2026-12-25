//! The processes of one game: start, freeze, end, and find again after the server was restarted.
//! Spec 05 §1.3, §1.4, §1.10, §5.3.

use std::{ffi::OsString, fs::File, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::Result;

/// The variable that names a session in the environment of its processes: `Local\GameCore-<32 hex>`.
///
/// The name is chosen and written in `session.json` before the start. If the server is cut before it could
/// write more, `reopen` finds the game by the name alone. On Windows it is also the name of the job.
pub const SESSION_VARIABLE: &str = "GAMECORE_JOB";

/// Changes to the server's own environment for a child.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvChange {
    pub set: Vec<(OsString, OsString)>,
    pub remove: Vec<OsString>,
}

/// One program to start.
#[derive(Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: EnvChange,
    /// `None`: the program's own folder on Windows, the server's on Linux.
    pub folder: Option<PathBuf>,
    /// Receives stdout and stderr of the whole tree, opened to append. `None`: discarded.
    pub log: Option<File>,
    /// Windows: with the player's rights, not the server's.
    pub as_user: bool,
    /// Windows: SHA-256 of the script, checked again once it is held open by its own first process.
    pub held_script: Option<[u8; 32]>,
    /// Who plays, for `Audio::streams`: letters, digits and `._-`.
    pub sound_id: Option<String>,
    /// Its threads that carry a call go before the games. On Linux it may ask for real time, and any other
    /// program may not: a game that did would silence the call.
    pub is_call: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnError {
    NotFound,
    NotExecutable,
    NeedsElevation,
    /// Windows: no shell of the player to borrow the rights from.
    NoShell,
    ScriptChanged,
    Other(String),
}

/// How a tree is found again. These are fields of a row of `config/session.json`: names never change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTree {
    /// Linux: the process group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgid: Option<i32>,
    /// The value of `SESSION_VARIABLE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// Windows: the present leader of the job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub boot_id: String,
    pub leader_start: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseHint {
    /// Linux: SIGTERM to the program itself.
    EndSignal,
    /// Ask its windows to close.
    CloseWindow,
}

/// The processes of one session. Dropping it never ends them.
pub trait Tree: Send + Sync {
    fn saved(&self) -> SavedTree;
    /// Whether any process is left.
    fn is_alive(&self) -> Result<bool>;
    /// All or nothing: on an error, what was frozen has been thawed.
    fn suspend(&self) -> Result<()>;
    fn resume(&self) -> Result<()>;
    /// Ends every process, frozen ones too. Linux also ends the Flatpak sandbox.
    fn terminate(&self) -> Result<()>;
    /// Asks once, waits for nothing. `false`: there was nobody to ask.
    fn ask_to_close(&self, how: CloseHint) -> Result<bool>;
    /// For `GameWindows`: whose windows are the game's.
    fn process_ids(&self) -> Vec<u32>;
}

pub trait Processes: Send + Sync {
    /// The child outlives the server: it is nobody's child on Linux, in a job without kill-on-close on Windows.
    fn spawn(&self, launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError>;
    /// Finds a saved tree again, only if boot and leader are the same. A tree saved before its start holds
    /// `job` alone, which no other tree can have. `command` is the program and its
    /// arguments as the session kept them: Linux reads the Flatpak id in it.
    fn reopen(&self, saved: &SavedTree, command: &[OsString]) -> Option<Box<dyn Tree>>;
    /// Installed memory, in bytes.
    fn installed_memory(&self) -> Option<u64>;
}
