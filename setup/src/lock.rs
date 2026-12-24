//! One install, update or uninstall at a time: they write the same record and move the same folder.

use std::{
    fs::{File, OpenOptions, TryLockError},
    path::Path,
};

use anyhow::{Context, Result, bail};

/// Given back when it is dropped, and by the system when this program dies: no number of a process that
/// another one may bear after a restart.
#[derive(Debug)]
pub struct Lock {
    _held: File,
}

impl Lock {
    /// `state` is written by administrators only: in a folder open to all, anybody could hold it for ever.
    pub fn take(state: &Path) -> Result<Self> {
        let path = state.join("setup.lock");
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
        let file = file.with_context(|| path.display().to_string())?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _held: file }),
            Err(TryLockError::WouldBlock) => bail!(
                "GameCore is already being installed, updated or removed on this PC. Wait until that is over, then try again."
            ),
            Err(TryLockError::Error(error)) => Err(error).with_context(|| path.display().to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R5, R91
    #[test]
    fn a_second_one_is_refused_and_a_dead_one_holds_nothing() {
        let state = tempfile::tempdir().unwrap();
        // What a power cut leaves: the file, and nobody who holds it.
        std::fs::write(state.path().join("setup.lock"), "4242").unwrap();
        let first = Lock::take(state.path()).unwrap();
        assert!(Lock::take(state.path()).unwrap_err().to_string().contains("already being installed"));
        drop(first);
        Lock::take(state.path()).unwrap();
    }
}
