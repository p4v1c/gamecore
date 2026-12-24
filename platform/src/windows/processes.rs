//! Windows: processes. Not written yet: every answer is "unavailable".

use std::ffi::OsString;

use crate::{Error, Launch, Processes, SavedTree, SpawnError, Tree};

#[derive(Default)]
pub struct WindowsProcesses;

impl Processes for WindowsProcesses {
    fn spawn(&self, _launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError> {
        Err(SpawnError::Other(Error::Unavailable.to_string()))
    }

    fn reopen(&self, _saved: &SavedTree, _command: &[OsString]) -> Option<Box<dyn Tree>> {
        None
    }

    fn installed_memory(&self) -> Option<u64> {
        None
    }
}
