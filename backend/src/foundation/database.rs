//! `playtime.db`: who played what, and for how long. Spec 01 §3.4.
//!
//! The present edition must still open this file: same tables, same text dates, no WAL. Its `sessions` table
//! was never written; it is left where it exists and not created.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use rusqlite::{Connection, ErrorCode};

use super::errors::Result;

const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS playtime (
        game_key      TEXT NOT NULL,
        system_id     TEXT NOT NULL,
        total_secs    INTEGER NOT NULL DEFAULT 0,
        session_count INTEGER NOT NULL DEFAULT 0,
        last_played   TEXT,
        PRIMARY KEY (system_id, game_key)
    );
    -- Every profile but the first, whose rows stay in `playtime` where they were before profiles.
    CREATE TABLE IF NOT EXISTS profile_playtime (
        profile_id    TEXT NOT NULL,
        game_key      TEXT NOT NULL,
        system_id     TEXT NOT NULL,
        total_secs    INTEGER NOT NULL DEFAULT 0,
        session_count INTEGER NOT NULL DEFAULT 0,
        last_played   TEXT,
        PRIMARY KEY (profile_id, system_id, game_key)
    );";

/// The first tables held one row per file name, so two consoles shared it. Rows are carried as they are:
/// nothing says how to split what was merged.
const WIDEN_KEY: &str = "
    CREATE TABLE playtime_new (
        game_key      TEXT NOT NULL,
        system_id     TEXT NOT NULL,
        total_secs    INTEGER NOT NULL DEFAULT 0,
        session_count INTEGER NOT NULL DEFAULT 0,
        last_played   TEXT,
        PRIMARY KEY (system_id, game_key)
    );
    INSERT INTO playtime_new (game_key, system_id, total_secs, session_count, last_played)
        SELECT game_key, system_id, total_secs, session_count, last_played FROM playtime;
    DROP TABLE playtime;
    ALTER TABLE playtime_new RENAME TO playtime;";

/// Every call blocks: call it on a worker.
pub struct Database {
    path: PathBuf,
    connection: Mutex<Option<Connection>>,
}

impl Database {
    /// Nothing is opened yet.
    pub fn new(path: PathBuf) -> Self {
        Self { path, connection: Mutex::new(None) }
    }

    /// Opens the file and brings its tables up to date. The server does not start without it.
    pub fn open(&self) -> Result<()> {
        self.run(|_| Ok(()))
    }

    /// Gives the connection to `work`.
    ///
    /// The disk of the file may go and come back, which leaves a connection that fails for ever. It is then
    /// opened anew and `work` runs a second time: write in one statement, or in one transaction.
    pub fn run<T>(&self, work: impl Fn(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut place = self.connection.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(connection) = place.as_mut() {
            match work(connection) {
                Err(error) if is_of_the_disk(&error) => {
                    log::warn!("{}: {error}, opened again", self.path.display());
                    *place = None;
                }
                answer => return Ok(answer?),
            }
        }
        Ok(work(place.insert(self.connect()?))?)
    }

    fn connect(&self) -> rusqlite::Result<Connection> {
        let mut connection = Connection::open(&self.path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        upgrade(&mut connection)?;
        Ok(connection)
    }
}

fn is_of_the_disk(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(
            ErrorCode::SystemIoFailure
                | ErrorCode::CannotOpen
                | ErrorCode::NotADatabase
                | ErrorCode::DatabaseCorrupt
                | ErrorCode::ReadOnly
        )
    )
}

/// The shape of the tables is their version: the present edition writes no number.
fn upgrade(connection: &mut Connection) -> rusqlite::Result<()> {
    // Dropped without a commit, it rolls back: nobody ever sees half a schema.
    let change = connection.transaction()?;
    change.execute_batch(TABLES)?;
    let key_position: i64 = change.query_row(
        "SELECT pk FROM pragma_table_info('playtime') WHERE name = 'system_id'",
        [],
        |row| row.get(0),
    )?;
    if key_position == 0 {
        change.execute_batch(WIDEN_KEY)?;
    }
    change.commit()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rusqlite::ffi;

    use super::*;
    use crate::foundation::Error;

    const OLD: &str = "CREATE TABLE playtime (game_key TEXT PRIMARY KEY, system_id TEXT NOT NULL,
            total_secs INTEGER NOT NULL DEFAULT 0, session_count INTEGER NOT NULL DEFAULT 0, last_played TEXT);
        CREATE TABLE sessions (id INTEGER PRIMARY KEY);
        INSERT INTO playtime VALUES ('Same.chd', 'ps1', 7200, 2, '2026-01-01T00:00:00+00:00');";

    fn rows(database: &Database) -> Vec<(String, String, i64)> {
        database
            .run(|connection| {
                let mut query = connection
                    .prepare("SELECT game_key, system_id, total_secs FROM playtime ORDER BY system_id")?;
                query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect()
            })
            .unwrap()
    }

    fn add(database: &Database, system: &str) {
        database
            .run(|connection| {
                connection.execute(
                    "INSERT INTO playtime VALUES ('Same.chd', ?1, 60, 1, NULL) ON CONFLICT DO UPDATE
                     SET total_secs = total_secs + excluded.total_secs",
                    [system],
                )
            })
            .unwrap();
    }

    // spec 01 R31
    #[test]
    fn the_same_file_on_two_consoles_has_two_rows() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::new(folder.path().join("playtime.db"));
        add(&database, "ps1");
        add(&database, "ps2");
        add(&database, "ps2");
        let wanted = [("Same.chd".into(), "ps1".into(), 60), ("Same.chd".into(), "ps2".into(), 120)];
        assert_eq!(rows(&database), wanted);
    }

    // spec 01 R32
    #[test]
    fn an_old_database_is_widened_without_losing_an_hour() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("playtime.db");
        Connection::open(&path).unwrap().execute_batch(OLD).unwrap();
        for _ in 0..2 {
            let database = Database::new(path.clone());
            assert_eq!(rows(&database), [("Same.chd".into(), "ps1".into(), 7200)]);
        }
        let database = Database::new(path);
        add(&database, "ps2");
        assert_eq!(rows(&database).len(), 2);
    }

    // spec 01 R32
    #[test]
    fn a_failed_upgrade_leaves_the_old_table_and_can_run_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("playtime.db");
        let old = Connection::open(&path).unwrap();
        // The name the upgrade needs is taken.
        old.execute_batch(&format!("{OLD} CREATE TABLE playtime_new (x);")).unwrap();
        assert!(Database::new(path.clone()).open().is_err());
        let hours: i64 = old.query_row("SELECT total_secs FROM playtime", [], |row| row.get(0)).unwrap();
        assert_eq!(hours, 7200);
        old.execute_batch("DROP TABLE playtime_new").unwrap();
        assert_eq!(rows(&Database::new(path)).len(), 1);
    }

    // spec 01 R33
    #[test]
    fn a_connection_whose_disk_went_away_is_opened_again_once() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::new(folder.path().join("playtime.db"));
        database.open().unwrap();
        let gone = || rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_IOERR), None);

        let calls = Cell::new(0);
        let answer = database.run(|_| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 { Err(gone()) } else { Ok(calls.get()) }
        });
        assert_eq!(answer.unwrap(), 2);
        assert!(matches!(database.run(|_| Err::<(), _>(gone())), Err(Error::Failed(_))));
        assert!(rows(&database).is_empty(), "a later call works again");
    }

    #[test]
    fn the_file_is_one_the_present_edition_opens() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::new(folder.path().join("playtime.db"));
        let (journal, tables) = database
            .run(|connection| {
                let journal: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
                let tables: i64 = connection.query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE type = 'table'",
                    [],
                    |row| row.get(0),
                )?;
                Ok((journal, tables))
            })
            .unwrap();
        assert_eq!((journal.as_str(), tables), ("delete", 2));
    }
}
