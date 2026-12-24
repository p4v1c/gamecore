//! Native ports: a script in a ROM folder that is a game of its own. Spec 02 §1.7, §1.12, §5.

pub mod linux_script;
pub mod windows_script;

use std::{
    ffi::OsString,
    fs::File,
    path::{Path, PathBuf},
};

use crate::{Result, roots::Roots};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortPermission {
    Allowed,
    NotAllowed,
    /// Windows, and a Linux disk that keeps no permissions: allowed only when the SHA-256 of its content is in the owner's list.
    IfListed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// What a script written for the owner starts.
#[derive(Debug, Clone, Copy)]
pub struct PortProgram<'a> {
    /// Absolute, or relative to the folder of the script.
    pub folder: &'a Path,
    /// The name of a file of that folder.
    pub entry: &'a str,
    /// As the owner typed them.
    pub args: &'a str,
    /// The values of the `gamecore-saves:` lines.
    pub saves: &'a [String],
}

/// Where the command that allows files goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortDesk {
    /// `is_own_window`: the window closes with the command, and its last words with it.
    Here { roots: Roots, is_own_window: bool },
    /// It ran in another window, with the rights of an administrator, and ended with this code.
    Elsewhere(u32),
}

pub trait Ports: Send + Sync {
    /// `.sh` or `.cmd`.
    fn suffix(&self) -> &'static str;
    /// Whether this file runs only with a permission: `.cmd` and `.lnk` on Windows, nothing on Linux.
    fn needs_permission(&self, file: &Path) -> bool;
    fn permission(&self, script: &Path) -> Result<PortPermission>;
    /// Linux: the executable bits of `held`, which is `script` opened. Never asked where a list decides.
    fn give_permission(&self, script: &Path, held: &File, is_given: bool) -> Result<()>;
    /// The file, opened. On Windows nobody can write, replace or delete it while this lives; Linux cannot
    /// forbid it.
    fn hold(&self, script: &Path) -> Result<File>;
    /// Windows: what a `.lnk` opens, in full, a line each for the program, its arguments and its folder.
    fn shortcut(&self, file: &Path) -> Result<Vec<String>>;
    /// The text of a comment line, `None` for a line that is not one.
    fn comment<'a>(&self, line: &'a str) -> Option<&'a str>;
    /// A folder as a header writes it: `~`, `@HOME@`, and on Windows `%APPDATA%` and `%LOCALAPPDATA%`. What is
    /// relative is relative to the script; `..` is left in it.
    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf;
    fn command(&self, script: &Path) -> PortCommand;
    /// The text of a script that starts this program.
    fn script(&self, program: &PortProgram<'_>) -> String;
    /// Whether the owner may name this file as a game.
    fn is_program(&self, file: &Path) -> bool;
    /// Why a script of this name could not be started.
    fn name_fault(&self, name: &str) -> Option<&'static str>;
    /// Windows: an administrator alone reads where GameCore is installed, so a command without that right
    /// starts itself again in a window that has it, and waits for its end. `Denied`: the person said no.
    fn command_desk(&self, found: Roots, args: &[String]) -> Result<PortDesk>;
}
