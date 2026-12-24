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
    held: File,
}

impl Lock {
    /// `state` is written by administrators only: in a folder open to all, anybody could hold it for ever.
    pub fn take(state: &Path) -> Result<Self> {
        let path = state.join("setup.lock");
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        // Whoever can read a file can lock it, and would block every install.
        #[cfg(target_os = "linux")]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path).with_context(|| path.display().to_string())?;
        match file.try_lock() {
            Ok(()) => Ok(Self { held: file }),
            Err(TryLockError::WouldBlock) => bail!(
                "GameCore is already being installed, updated or removed on this PC. Wait until that is over, then try again."
            ),
            Err(TryLockError::Error(error)) => Err(error).with_context(|| path.display().to_string()),
        }
    }
}

impl Drop for Lock {
    /// Closing the file is not enough: a program another thread starts holds a copy of it for an instant.
    fn drop(&mut self) {
        let _ = self.held.unlock();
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

    /// A program on its way up holds a copy of every open file of ours for an instant.
    #[cfg(target_os = "linux")]
    #[test]
    fn it_is_free_at_once_while_other_threads_start_programs() {
        let state = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..100 {
                        std::process::Command::new("/bin/true").output().unwrap();
                    }
                });
            }
            for _ in 0..5000 {
                drop(Lock::take(state.path()).unwrap());
            }
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_an_administrator_can_hold_it() {
        use std::os::unix::fs::PermissionsExt;
        let state = tempfile::tempdir().unwrap();
        let _lock = Lock::take(state.path()).unwrap();
        let rights = std::fs::metadata(state.path().join("setup.lock")).unwrap().permissions().mode();
        assert_eq!(rights & 0o777, 0o600);
    }
}
