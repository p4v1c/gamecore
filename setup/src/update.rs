//! Replaces the program folder by another version, so that no failure and no power cut can leave a PC without
//! a whole one, and no file of the player is ever touched.
//!
//! ```text
//! fetch   as the server's account: download, checksum, signature
//! apply   as an administrator: signature again on its own copy, unpack, try it
//!         no game -> guard on -> stop -> swap -> refresh -> start -> does it answer? -> guard off
//!         otherwise the version before comes back
//! guard   at the next start of the PC, when `apply` was cut
//! ```

pub mod apply;
pub mod fetch;
pub mod guard;
pub mod last;
pub mod plan;
pub mod swap;
#[cfg(test)]
pub(crate) mod testing;

use std::path::{Path, PathBuf};

/// Under the installer's state folder. The player cannot write in it.
pub fn folder(state: &Path) -> PathBuf {
    state.join("update")
}

/// What the second half says: nobody hears it while GameCore restarts.
pub fn log_file(state: &Path) -> PathBuf {
    folder(state).join("update.log")
}

/// `GameCore 1.2.3`, for a sentence.
pub(crate) fn spoken(version: &str) -> &str {
    version.trim().trim_start_matches('v')
}
