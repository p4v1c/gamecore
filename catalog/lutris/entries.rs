//! Linux: a file for each game installed in Lutris, `Celeste.lutris`, that holds its number there.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

use platform::files;
use rusqlite::{Connection, OpenFlags, OptionalExtension, types::ValueRef};
use serde_json::{Value, json};

use super::{
    names::{Wanted, plan},
    places::Places,
};
use crate::foundation::errors::Result;

const SUFFIX: &str = ".lutris";
const KEY: &str = "lutrisId";
/// Lutris may be writing.
const BUSY: Duration = Duration::from_secs(1);
const LONGEST_FILE: u64 = 64 * 1024;
/// A disk takes 255 bytes: room for the suffix and ` - gog`.
const LONGEST_NAME: usize = 180;
const COVERS: [&str; 3] = ["webp", "png", "jpg"];

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    id: i64,
    name: String,
    slug: String,
    runner: String,
    service: String,
}

impl Game {
    fn entry(&self) -> Value {
        json!({KEY: self.id, "name": self.name, "slug": self.slug, "runner": self.runner,
            "service": self.service})
    }

    fn names(&self) -> Vec<String> {
        let base = stem(&self.name, &self.slug);
        let origin = if self.service.is_empty() { &self.runner } else { &self.service };
        let mut names = vec![base.clone()];
        if !origin.is_empty() {
            names.push(format!("{base} - {}", stem(origin, "")));
        }
        names.push(format!("{base} - {}", self.id));
        names.into_iter().map(|name| name + SUFFIX).collect()
    }
}

fn open(library: &Path) -> rusqlite::Result<Connection> {
    let library = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    library.busy_timeout(BUSY)?;
    Ok(library)
}

/// Those installed and not hidden, by number. An error: it could not be read, and nothing is known.
pub fn installed(library: &Path) -> rusqlite::Result<Vec<Game>> {
    let library = open(library)?;
    let text = |value: ValueRef<'_>| match value {
        ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
        ValueRef::Integer(number) => number.to_string(),
        _ => String::new(),
    };
    let mut asked =
        library.prepare("SELECT id, name, slug, runner, service FROM games WHERE installed = 1")?;
    let rows = asked.query_map([], |row| {
        let [name, slug, runner, service] =
            [row.get_ref(1)?, row.get_ref(2)?, row.get_ref(3)?, row.get_ref(4)?].map(text);
        let id = row.get(0)?;
        let name = [name, slug.clone(), format!("{id}")].into_iter().find(|name| !name.is_empty());
        Ok(Game { id, name: name.unwrap_or_default(), slug, runner, service })
    })?;
    let mut games = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let hidden = "SELECT gc.game_id FROM games_categories gc JOIN categories c ON c.id = gc.category_id \
        WHERE c.name = '.hidden'";
    // A library of before the categories has no such table.
    if let Ok(mut asked) = library.prepare(hidden) {
        let hidden = asked.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<BTreeSet<i64>>>()?;
        games.retain(|game| !hidden.contains(&game.id));
    }
    games.sort_by_key(|game| game.id);
    Ok(games)
}

/// The name of the settings of a game, in the folder `games` of Lutris.
pub fn settings_name(library: &Path, id: i64) -> Option<String> {
    let library = open(library).ok()?;
    let asked = library.query_row("SELECT configpath FROM games WHERE id = ?", [id], |row| row.get(0));
    asked.optional().ok()?.filter(|name: &String| is_slug(name))
}

fn is_slug(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    text.bytes().next().is_some_and(is_plain)
        && text.bytes().all(|byte| is_plain(byte) || matches!(byte, b'.' | b'_' | b'-'))
}

/// A title as the name of a file.
fn stem(title: &str, other: &str) -> String {
    let plain = |text: &str| {
        let is_forbidden = |letter: char| letter.is_control() || matches!(letter, '/' | '\\');
        let words = text.split(|letter: char| letter.is_whitespace() || is_forbidden(letter));
        let text = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
        text.trim_matches([' ', '.']).to_owned()
    };
    let name = [plain(title), plain(other), "Game".to_owned()].into_iter().find(|name| !name.is_empty());
    let name = name.unwrap_or_default();
    let end = (0..=LONGEST_NAME.min(name.len())).rev().find(|end| name.is_char_boundary(*end));
    name.get(..end.unwrap_or_default()).unwrap_or_default().trim_end_matches([' ', '.']).to_owned()
}

/// `None`: not a file of ours.
fn read(path: &Path) -> Option<(i64, Value)> {
    fs::metadata(path).ok().filter(|found| found.is_file() && found.len() <= LONGEST_FILE)?;
    let entry: Value = serde_json::from_slice(&files::read_shared(path).ok()?).ok()?;
    Some((entry.get(KEY)?.as_i64()?, entry))
}

/// The number Lutris gives to the game of a file.
pub fn game_of(path: &Path) -> Option<i64> {
    read(path).map(|(id, _)| id)
}

/// Makes the folder say what Lutris has. `covers`: where those of this console are.
pub fn sync(folder: &Path, covers: &Path, places: &Places, games: &[Game]) -> Result<()> {
    let (mut ours, mut entries, mut others) = (BTreeMap::new(), BTreeMap::new(), BTreeSet::new());
    if folder.is_dir() {
        for found in fs::read_dir(folder)? {
            let found = found?;
            let name = found.file_name().to_string_lossy().into_owned();
            let is_named = name.to_lowercase().ends_with(SUFFIX);
            match is_named.then(|| read(&found.path())).flatten() {
                Some((id, entry)) => {
                    ours.insert(name.clone(), id.to_string());
                    entries.insert(name, entry);
                }
                None => drop(others.insert(name.to_lowercase())),
            }
        }
    }
    let wanted: Vec<Wanted> = games
        .iter()
        .map(|game| Wanted { id: game.id.to_string(), names: game.names(), is_ready: true })
        .collect();
    let gone: BTreeSet<String> = ours
        .iter()
        .filter(|(_, id)| !wanted.iter().any(|game| game.id == **id))
        .map(|(name, _)| name.clone())
        .collect();
    let plan = plan(&wanted, &ours, &gone, &others);
    if !plan.is_empty() {
        fs::create_dir_all(folder)?;
    }
    for (name, at) in &plan {
        let Some(game) = games.get(*at) else { continue };
        let entry = game.entry();
        if entries.get(name) != Some(&entry) {
            let text = serde_json::to_string_pretty(&entry)? + "\n";
            files::write_atomically(&folder.join(name), text.as_bytes())?;
        }
        if let Err(error) = place_cover(game, name.strip_suffix(SUFFIX).unwrap_or(name), covers, places) {
            log::debug!("{name}: no cover of Lutris: {error}");
        }
    }
    // A second file of one game goes too: the first one has its hours.
    for name in ours.keys().filter(|name| !plan.contains_key(*name)) {
        fs::remove_file(folder.join(name))?;
    }
    Ok(())
}

/// The picture Lutris has, unless the game has one.
fn place_cover(game: &Game, stem: &str, covers: &Path, places: &Places) -> std::io::Result<()> {
    if !is_slug(&game.slug) || COVERS.iter().any(|kind| covers.join(format!("{stem}.{kind}")).exists()) {
        return Ok(());
    }
    let picture = places.cover(&game.slug);
    if !picture.is_file() {
        return Ok(());
    }
    fs::create_dir_all(covers)?;
    files::write_atomically(&covers.join(format!("{stem}.jpg")), &files::read_shared(&picture)?)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A library of Lutris: number, title, slug, whether it is installed.
    pub fn library(path: &Path, games: &[(i64, &str, &str, bool)]) {
        let _ = fs::remove_file(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let library = Connection::open(path).unwrap();
        library
            .execute_batch(
                "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, runner TEXT, service TEXT,
                 installed INTEGER, configpath TEXT)",
            )
            .unwrap();
        for (id, name, slug, is_installed) in games {
            library
                .execute(
                    "INSERT INTO games VALUES (?, ?, ?, 'wine', NULL, ?, ?)",
                    (id, name, slug, is_installed, format!("{slug}-1")),
                )
                .unwrap();
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    // spec 07 R54
    #[test]
    fn the_folder_follows_lutris_and_a_game_keeps_its_name() {
        let home = tempfile::tempdir().unwrap();
        let places = Places::of(home.path(), "net.lutris.Lutris");
        let (folder, covers) = (home.path().join("roms"), home.path().join("covers"));
        let bring = |games: &[(i64, &str, &str, bool)]| {
            library(&places.library(), games);
            sync(&folder, &covers, &places, &installed(&places.library()).unwrap()).unwrap();
        };
        fs::create_dir_all(places.cover("x").parent().unwrap()).unwrap();
        fs::write(places.cover("celeste"), "picture").unwrap();
        bring(&[(1, "Celeste", "celeste", true), (2, "Hades / II", "hades", true), (3, "Off", "off", false)]);
        assert_eq!(names(&folder), ["Celeste.lutris", "Hades II.lutris"]);
        assert_eq!(names(&covers), ["Celeste.jpg"]);
        assert_eq!(game_of(&folder.join("Celeste.lutris")), Some(1));

        fs::write(folder.join("Mine.lutris"), "mine").unwrap();
        fs::write(folder.join("Port.sh"), "").unwrap();
        bring(&[
            (1, "Celeste Classic", "celeste", true),
            (4, "HADES II", "hades", true),
            (5, "Mine", "m", true),
        ]);
        // Renamed in Lutris; installed again under a new number; a name the player took.
        assert_eq!(
            names(&folder),
            ["Celeste.lutris", "Hades II.lutris", "Mine - wine.lutris", "Mine.lutris", "Port.sh"]
        );
        assert_eq!(game_of(&folder.join("Hades II.lutris")), Some(4));
        fs::write(places.library(), "damaged").unwrap();
        assert!(installed(&places.library()).is_err());
    }

    #[test]
    fn a_hidden_game_stays_hidden() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pga.db");
        library(&path, &[(1, "Seen", "seen", true), (2, "Hidden", "hidden", true)]);
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE categories (id INTEGER, name TEXT);
                 CREATE TABLE games_categories (game_id INTEGER, category_id INTEGER);
                 INSERT INTO categories VALUES (7, '.hidden');
                 INSERT INTO games_categories VALUES (2, 7);",
            )
            .unwrap();
        let games = installed(&path).unwrap();
        assert_eq!(games.iter().map(|game| game.id).collect::<Vec<_>>(), [1]);
        assert_eq!(settings_name(&path, 1).as_deref(), Some("seen-1"));
        assert_eq!(settings_name(&path, 9), None);
    }

    #[test]
    fn a_title_becomes_a_name() {
        assert_eq!(stem("  .Doom\\3/ BFG. ", ""), "Doom 3 BFG");
        assert_eq!((stem("...", "slug"), stem("", "")), ("slug".to_owned(), "Game".to_owned()));
        let long = stem(&"é".repeat(120), "");
        assert_eq!((long.len(), long.chars().count()), (180, 90));
    }
}
