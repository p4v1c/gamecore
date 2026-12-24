//! The LaunchBox dump, indexed on the disk: no account, no network. Spec 03 §2.9, §3.2, §4.7.

mod build;
mod search;

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::App;

pub use build::build;
pub use search::search;

pub const NAME: &str = "launchbox";
/// An index of another version fails every question.
const SCHEMA: &str = "2";
const FILE: &str = "launchbox.sqlite";

/// `None`: missing, unreadable or of another version. Opened for one question, so that it can be replaced.
fn open(folder: &Path) -> Option<Connection> {
    let path = folder.join(FILE);
    if !path.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let index = Connection::open_with_flags(path, flags).ok()?;
    let schema: Option<String> =
        index.query_row("SELECT value FROM meta WHERE key = 'schema'", [], |row| row.get(0)).ok();
    (schema.as_deref() == Some(SCHEMA)).then_some(index)
}

pub fn is_ready(app: &App) -> bool {
    open(&app.paths.media_index()).is_some()
}

#[cfg(test)]
mod tests;
