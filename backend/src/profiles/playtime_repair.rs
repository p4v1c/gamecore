//! Once per start: hours filed under a file the library no longer lists follow the one it lists for the same
//! disc. Spec 04 §1.3.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::{
    App,
    foundation::{SystemId, errors::Result},
    library, packs,
};

/// The name of each file in lower case, to the one the library lists.
type Renames = HashMap<String, String>;

/// Gives the rows moved. Blocks.
pub fn repair_playtime(app: &App) -> Result<usize> {
    let tiles = packs::tiles(app)?;
    let renames = tiles.iter().map(|tile| (tile.id.clone(), library::shown_instead(app, tile)));
    let renames: Vec<_> = renames.filter(|(_, renames)| !renames.is_empty()).collect();
    if renames.is_empty() { Ok(0) } else { app.db.run(|connection| rekey(connection, &renames)) }
}

fn rekey(connection: &mut Connection, renames: &[(SystemId, Renames)]) -> rusqlite::Result<usize> {
    let transaction = connection.transaction()?;
    let mut moved = 0;
    for (system, renames) in renames {
        // The first profile's table has no column for the owner: a constant stands there.
        for (table, profile, target) in
            [("playtime", "''", "''"), ("profile_playtime", "profile_id", "profile_playtime.profile_id")]
        {
            let rows: Vec<(i64, String, String)> = transaction
                .prepare(&format!("SELECT rowid, game_key, {profile} FROM {table} WHERE system_id = ?1"))?
                .query_map([system.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (row, key, owner) in rows {
                let Some(shown) = renames.get(&key.to_lowercase()).filter(|shown| **shown != key) else {
                    continue;
                };
                let merged = transaction.execute(
                    &format!(
                        "UPDATE {table} SET
                             total_secs = {table}.total_secs + old.total_secs,
                             session_count = {table}.session_count + old.session_count,
                             last_played = nullif(max(ifnull({table}.last_played, ''),
                                                      ifnull(old.last_played, '')), '')
                         FROM (SELECT * FROM {table} WHERE rowid = ?1) AS old
                         WHERE {table}.system_id = ?2 AND {table}.game_key = ?3 AND {target} = ?4"
                    ),
                    params![row, system.as_str(), shown, owner],
                )?;
                if merged == 0 {
                    let rename = format!("UPDATE {table} SET game_key = ?2 WHERE rowid = ?1");
                    transaction.execute(&rename, params![row, shown])?;
                } else {
                    transaction.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [row])?;
                }
                log::info!("the hours of {system}/{key} are {shown}'s now");
                moved += 1;
            }
        }
    }
    transaction.commit()?;
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::database::Database;

    // spec 04 R19; spec 01 R35; spec 02 R17, R18, R21; the hours of the other profiles stayed under the old name (X1)
    #[test]
    fn hours_move_for_every_profile_are_added_and_move_once() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::new(folder.path().join("db"));
        database
            .run(|connection| {
                connection.execute_batch(
                    "INSERT INTO playtime VALUES ('Comet.bin', 'ps1', 100, 2, '2026-01-02'),
                        ('Comet.cue', 'ps1', 10, 1, '2026-01-01'), ('Comet.bin', 'saturn', 5, 1, NULL);
                     INSERT INTO profile_playtime VALUES ('b2', 'COMET.BIN', 'ps1', 7, 1, NULL),
                        ('c3', 'Comet.bin', 'ps1', 1, 1, NULL), ('c3', 'Comet.cue', 'ps1', 2, 1, NULL);",
                )
            })
            .unwrap();
        let renames =
            [(SystemId::parse("ps1").unwrap(), [("comet.bin".to_owned(), "Comet.cue".to_owned())].into())];
        assert_eq!(database.run(|connection| rekey(connection, &renames)).unwrap(), 3);
        assert_eq!(database.run(|connection| rekey(connection, &renames)).unwrap(), 0);
        let rows: Vec<String> = database
            .run(|connection| {
                connection
                    .prepare(
                        "SELECT '' AS who, * FROM playtime UNION ALL SELECT * FROM profile_playtime
                         ORDER BY who, system_id",
                    )?
                    .query_map([], |row| {
                        let last: Option<String> = row.get(5)?;
                        Ok(format!(
                            "{} {} {} {} {} {last:?}",
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, i64>(4)?
                        ))
                    })?
                    .collect()
            })
            .unwrap();
        assert_eq!(
            rows,
            [
                " Comet.cue ps1 110 3 Some(\"2026-01-02\")",
                " Comet.bin saturn 5 1 None",
                "b2 Comet.cue ps1 7 1 None",
                "c3 Comet.cue ps1 3 2 None",
            ]
        );
    }
}
