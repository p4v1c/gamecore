//! Windows: the programs that only their maker's own installer puts there, and what they wrote in the
//! registry. Linux has neither.

use std::{ffi::OsString, path::Path, time::Duration};

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hive {
    /// Of the account GameCore runs in.
    User,
    /// Of every account whose session is open, each under its own number.
    Users,
    Machine,
    /// The part of the PC's that programs of 32 bits see.
    Machine32,
}

pub trait Installers: Send + Sync {
    /// The names right under a key. Empty when there is no such key; an error when it cannot be read.
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>>;
    /// A text. `None`: it is not there.
    fn value(&self, hive: Hive, key: &str, name: &str) -> Option<String>;
    /// Nothing when it is not there.
    fn forget_value(&self, hive: Hive, key: &str, name: &str) -> Result<()>;
    /// With all that is under it. Nothing when it is not there.
    fn forget_key(&self, hive: Hive, key: &str) -> Result<()>;
    /// Who signed a program. `None`: nobody whom this system trusts.
    fn signer(&self, program: &Path) -> Result<Option<String>>;
    /// Runs an installer to its end. Gives its code.
    fn run(&self, installer: &Path, args: &[OsString], limit: Duration) -> Result<i32>;
    /// Starts a program on a desktop nobody sees, and leaves it there until `is_done` or the limit. `false`: the
    /// limit came first. The program may still run after it.
    fn run_unseen(
        &self,
        program: &Path,
        args: &str,
        is_done: &mut dyn FnMut() -> bool,
        limit: Duration,
    ) -> Result<bool>;
}
