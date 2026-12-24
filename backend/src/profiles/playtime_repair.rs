//! Once per start: hours filed under a file the library no longer lists follow the one it lists for the same
//! disc. Spec 04 §1.3.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
    sync::LazyLock,
};

use platform::files;
use regex::Regex;
use rusqlite::{Connection, params};

use crate::{
    App,
    foundation::{SystemId, errors::Result, text},
    library, packs,
};

const DESCRIPTORS: [&str; 6] = [".cue", ".gdi", ".m3u", ".ccd", ".mds", ".toc"];
const TRACKS: [&str; 4] = [".bin", ".img", ".iso", ".raw"];

/// A list of a hundred tracks is under 20 kB.
const LARGEST: u64 = 1024 * 1024;

/// What a descriptor names: quoted in a `.cue`, bare in a `.gdi`.
#[expect(clippy::unwrap_used, reason = "a fixed pattern, which the tests compile")]
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)"([^"]+)"|([^\s"]+\.(?:bin|img|iso|raw|cue|chd|wav|mp3|ogg|flac))"#).unwrap()
});

/// The name of each file in lower case, to the one the library lists.
type Renames = HashMap<String, String>;

/// Gives the rows moved. Blocks.
pub fn repair_playtime(app: &App) -> Result<usize> {
    let mut renames = Vec::new();
    for tile in packs::tiles(app)?.iter() {
        if tile.is_app() || tile.scan_dirs || tile.ports_only {
            continue;
        }
        let roms = tile.roms_path.as_deref().and_then(|roms| app.paths.resolve_data_path(roms));
        let Some(names) = roms.as_deref().and_then(file_names) else { continue };
        let groups = disc_groups(roms.as_deref().unwrap_or(Path::new("")), &names);
        if groups.is_empty() {
            continue;
        }
        match library::list(app, &tile.id) {
            Ok(games) => {
                let listed: Vec<_> = games.into_iter().map(|game| game.filename).collect();
                renames.push((tile.id.clone(), renames_of(&groups, &listed)));
            }
            Err(error) => log::warn!("the hours of {} are not looked at: {}", tile.id, error.words()),
        }
    }
    let renames: Vec<_> = renames.into_iter().filter(|(_, renames)| !renames.is_empty()).collect();
    if renames.is_empty() { Ok(0) } else { app.db.run(|connection| rekey(connection, &renames)) }
}

fn file_names(folder: &Path) -> Option<Vec<String>> {
    let entries = fs::read_dir(folder).ok()?.flatten();
    let mut names: Vec<_> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    Some(names)
}

fn has_suffix(name: &str, suffixes: &[&str]) -> bool {
    suffixes.contains(&text::suffix(name).to_lowercase().as_str())
}

/// Every file of a disc, in lower case, by what a descriptor names and by what has its name: a dump that was
/// renamed still has the old name in its `.cue`.
// ponytail: the library needs the same groups to hide tracks; one of the two copies goes once it gives them.
fn disc_groups(folder: &Path, names: &[String]) -> Vec<BTreeSet<String>> {
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    let mut stems: HashMap<String, &str> = HashMap::new();
    let stem = |name: &str| text::stem(name).trim().to_lowercase();
    for descriptor in names.iter().filter(|name| has_suffix(name, &DESCRIPTORS)) {
        stems.entry(stem(descriptor)).or_insert(descriptor);
        let path = folder.join(descriptor);
        // A pipe never ends, and an image under the name of a list would fill the memory.
        if !fs::metadata(&path).is_ok_and(|found| found.is_file() && found.len() <= LARGEST) {
            continue;
        }
        let Ok(bytes) = files::read_shared(&path) else { continue };
        for reference in references(descriptor, &String::from_utf8_lossy(&bytes)) {
            // A list may point into a folder.
            let name = text::base_name(reference.trim()).to_lowercase();
            if !name.is_empty() {
                owners.entry(name).or_insert(descriptor);
            }
        }
    }
    for track in names.iter().filter(|name| has_suffix(name, &TRACKS)) {
        if let Some(descriptor) = stems.get(&stem(track)) {
            owners.entry(track.to_lowercase()).or_insert(descriptor);
        }
    }
    let mut groups: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (member, descriptor) in owners {
        groups.entry(descriptor).or_insert_with(|| [descriptor.to_lowercase()].into()).insert(member);
    }
    groups.into_values().collect()
}

fn references<'t>(descriptor: &str, content: &'t str) -> Vec<&'t str> {
    if has_suffix(descriptor, &[".m3u"]) {
        // Bare paths, often with spaces.
        return content.lines().filter(|line| !line.trim_start().starts_with('#')).collect();
    }
    let names = REFERENCE.captures_iter(content);
    names.filter_map(|name| Some(name.get(1).or(name.get(2))?.as_str())).collect()
}

/// It works both ways: from the track to its descriptor, or back in a grid that does not scan descriptors.
fn renames_of(groups: &[BTreeSet<String>], listed: &[String]) -> Renames {
    let mut renames = Renames::new();
    for group in groups {
        let Some(shown) = listed.iter().find(|name| group.contains(&name.to_lowercase())) else { continue };
        // A disc listed under its own name keeps its hours: two of them may be named by one list.
        let hidden = group.iter().filter(|member| !listed.iter().any(|name| name.to_lowercase() == **member));
        renames.extend(hidden.map(|member| (member.clone(), shown.clone())));
    }
    renames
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

    fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            fs::write(folder.path().join(name), text).unwrap();
        }
        let names = file_names(folder.path()).unwrap();
        (folder, names)
    }

    fn renames(files: &[(&str, &str)], listed: &[&str]) -> Vec<(String, String)> {
        let (folder, names) = folder(files);
        let listed: Vec<_> = listed.iter().map(|name| (*name).to_owned()).collect();
        let mut renames: Vec<_> =
            renames_of(&disc_groups(folder.path(), &names), &listed).into_iter().collect();
        renames.sort();
        renames
    }

    fn pair(from: &str, to: &str) -> (String, String) {
        (from.to_owned(), to.to_owned())
    }

    const DUMP: [(&str, &str); 3] = [
        ("Comet.cue", "FILE \"Comet (Track 1).bin\" BINARY\nFILE \"Comet (Track 2).bin\" BINARY"),
        ("Comet (Track 1).bin", ""),
        ("Comet (Track 2).bin", ""),
    ];

    // spec 04 R19
    #[test]
    fn the_library_says_which_file_stands_for_a_disc() {
        assert_eq!(
            renames(&DUMP, &["Comet.cue"]),
            [pair("comet (track 1).bin", "Comet.cue"), pair("comet (track 2).bin", "Comet.cue")]
        );
        assert_eq!(
            renames(&DUMP[..2], &["Comet (Track 1).bin"]),
            [pair("comet (track 2).bin", "Comet (Track 1).bin"), pair("comet.cue", "Comet (Track 1).bin")]
        );
        assert_eq!(renames(&DUMP, &[]), []);
        assert_eq!(renames(&[("a.nes", ""), ("b.bin", "")], &["a.nes", "b.bin"]), []);
    }

    #[test]
    fn a_renamed_dump_and_a_list_of_discs_are_groups_too() {
        let renamed = [("Dragon .cue", "FILE \"Dragon (Europe).bin\" BINARY"), ("Dragon .bin", "")];
        assert!(renames(&renamed, &["Dragon .cue"]).contains(&pair("dragon .bin", "Dragon .cue")));
        let discs = [("FF IX.m3u", "# two\nFF IX (Disc 1).chd\nsub/FF IX (Disc 2).chd\n")];
        assert_eq!(
            renames(&discs, &["FF IX.m3u"]),
            [pair("ff ix (disc 1).chd", "FF IX.m3u"), pair("ff ix (disc 2).chd", "FF IX.m3u")]
        );
        assert_eq!(
            renames(&[("d.gdi", "2\n1 0 4 2352 track01.bin 0")], &["d.gdi"]),
            [pair("track01.bin", "d.gdi")]
        );
    }

    // spec 04 R19
    #[test]
    fn a_descriptor_that_cannot_be_one_is_not_read() {
        let huge = format!("{}\nFILE \"Comet (Track 1).bin\" BINARY", " ".repeat(LARGEST as usize));
        assert_eq!(renames(&[("Comet.cue", &huge), DUMP[1]], &["Comet.cue"]), []);
        #[cfg(unix)]
        {
            let (folder, _) = folder(&[]);
            let pipe = folder.path().join("x.m3u");
            assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
            assert!(disc_groups(folder.path(), &["x.m3u".to_owned()]).is_empty(), "a pipe never ends");
        }
    }

    // spec 04 R19; the hours of the other profiles stayed under the old name (X1)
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
            [(SystemId::parse("ps1").unwrap(), [pair("comet.bin", "Comet.cue")].into_iter().collect())];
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
