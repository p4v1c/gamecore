//! Turns the LaunchBox dump into the index: 106 MB downloaded, one to two minutes of work, 234 MB kept.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, bail};
use flate2::{Compression, write::ZlibEncoder};
use platform::files;
use quick_xml::{Reader, events::Event};
use rusqlite::{Connection, Statement, params};
use zip::ZipArchive;

use super::{FILE, SCHEMA};
use crate::{
    App,
    foundation::url::Url,
    media::{
        game::create_folder,
        matching::normalize,
        web::{self, Caller},
    },
};

const DUMP: &str = "https://gamesdb.launchbox-app.com/Metadata.zip";
const DUMP_FILE: &str = "Metadata.zip";
const UNFINISHED: &str = "launchbox.tmp";
const DUMP_BYTES: u64 = 512 << 20;
const DUMP_LIMIT: Duration = Duration::from_secs(3600);
/// What the dump may hold once unpacked, and one of its fields.
const XML_BYTES: u64 = 4 << 30;
const FIELD_BYTES: usize = 1 << 20;
/// Asked between two games of the dump this often.
const LOOK_EVERY: usize = 2000;

const TABLES: &str = "
    PRAGMA journal_mode = OFF;
    PRAGMA synchronous = OFF;
    CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, norm TEXT, platform TEXT, year TEXT,
        overview BLOB, developer TEXT, publisher TEXT, genres TEXT, players TEXT, rating REAL,
        rating_count INTEGER, esrb TEXT, released TEXT, coop INTEGER, video_url TEXT, wiki_url TEXT);
    CREATE TABLE alts (gid INTEGER, norm TEXT);
    CREATE TABLE images (gid INTEGER, type TEXT, region TEXT, filename TEXT);
    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
    CREATE TEMP TABLE mame (file TEXT, norm TEXT);";
const INDEXES: &str = "
    CREATE INDEX idx_games_norm ON games(norm);
    CREATE INDEX idx_games_plat ON games(platform);
    CREATE INDEX idx_alts_norm ON alts(norm);
    CREATE INDEX idx_images_gid ON images(gid);";
/// `mslug` becomes one more name of "Metal Slug: Super Vehicle-001": no search by title would find it.
const ARCADE: &str = "
    CREATE TEMP TABLE arcade AS SELECT id AS gid, norm FROM games
        WHERE platform IN ('Arcade', 'Sega Naomi', 'Sega Naomi 2', 'Sammy Atomiswave');
    INSERT INTO arcade SELECT gid, norm FROM alts WHERE gid IN (SELECT gid FROM arcade);
    INSERT INTO alts SELECT DISTINCT gid, file FROM mame JOIN arcade USING (norm);";

/// `goes_on` is asked now and then: it may wait, and `false` gives up. The former index stays until the new
/// one is whole. Gives the number of games.
pub fn build(app: &App, mut goes_on: impl FnMut() -> bool) -> anyhow::Result<usize> {
    let folder = app.paths.media_index();
    create_folder(&app.paths, &folder)?;
    let made = download_and_index(app, &folder, &mut goes_on);
    remove_leftovers(&folder);
    made
}

/// What a build that was cut leaves: 340 MB.
fn remove_leftovers(folder: &Path) {
    for name in [DUMP_FILE, UNFINISHED] {
        let _ = fs::remove_file(folder.join(name));
    }
}

fn download_and_index(app: &App, folder: &Path, goes_on: &mut impl FnMut() -> bool) -> anyhow::Result<usize> {
    let (dump, unfinished) = (folder.join(DUMP_FILE), folder.join(UNFINISHED));
    remove_leftovers(folder);
    web::to_file(app, &Url::new(DUMP), Caller::Scraper, DUMP_LIMIT, DUMP_BYTES, &dump)
        .context("the dump did not come")?;
    let games = index(&dump, &unfinished, goes_on)?;
    // SQLite was told not to wait for the disk.
    File::options().write(true).open(&unfinished)?.sync_all()?;
    files::replace_file(&unfinished, &folder.join(FILE))?;
    Ok(games)
}

fn index(dump: &Path, target: &Path, goes_on: &mut impl FnMut() -> bool) -> anyhow::Result<usize> {
    let mut dump = ZipArchive::new(BufReader::new(File::open(dump)?))?;
    let mut index = Connection::open(target)?;
    index.execute_batch(TABLES)?;
    let all = index.transaction()?;
    let games = {
        let mut rows = Rows::new(&all)?;
        let mut read = 0;
        let mut each = |kind: &str, fields: &Fields| {
            read += 1;
            if read % LOOK_EVERY == 0 && !goes_on() {
                bail!("stopped");
            }
            rows.add(kind, fields)
        };
        let kinds = ["Game", "GameImage", "GameAlternateName"];
        read_records(BufReader::new(dump.by_name("Metadata.xml")?.take(XML_BYTES)), &kinds, &mut each)?;
        // Not in every dump.
        if dump.index_for_name("Mame.xml").is_some() {
            let mame = dump.by_name("Mame.xml")?.take(XML_BYTES);
            read_records(BufReader::new(mame), &["MameFile"], &mut each)?;
        }
        rows.count
    };
    if games == 0 {
        bail!("the dump holds no game");
    }
    all.execute_batch(INDEXES)?;
    all.execute_batch(ARCADE)?;
    let built_at = jiff::Timestamp::now().as_second().to_string();
    for (key, value) in [("built_at", built_at.as_str()), ("source", DUMP), ("schema", SCHEMA)] {
        all.execute("INSERT INTO meta VALUES (?, ?)", [key, value])?;
    }
    all.commit()?;
    Ok(games)
}

struct Rows<'a> {
    count: usize,
    game: Statement<'a>,
    image: Statement<'a>,
    other_name: Statement<'a>,
    mame: Statement<'a>,
}

impl<'a> Rows<'a> {
    fn new(index: &'a Connection) -> rusqlite::Result<Self> {
        Ok(Self {
            count: 0,
            game: index.prepare(
                "INSERT OR IGNORE INTO games VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?,
            image: index.prepare("INSERT INTO images VALUES (?, ?, ?, ?)")?,
            other_name: index.prepare("INSERT INTO alts VALUES (?, ?)")?,
            mame: index.prepare("INSERT INTO mame VALUES (?, ?)")?,
        })
    }

    fn add(&mut self, kind: &str, fields: &Fields) -> anyhow::Result<()> {
        let text = |name: &str| fields.get(name).map_or("", |text| text.trim());
        let id = || text("DatabaseID").parse::<i64>().ok();
        match kind {
            "MameFile" => {
                self.mame.execute([normalize(text("FileName")), normalize(text("Name"))])?;
            }
            "GameImage" => {
                if let Some(id) = id().filter(|_| !text("FileName").is_empty()) {
                    self.image.execute(params![id, text("Type"), text("Region"), text("FileName")])?;
                }
            }
            "GameAlternateName" => {
                if let Some(id) = id().filter(|_| !text("AlternateName").is_empty()) {
                    self.other_name.execute(params![id, normalize(text("AlternateName"))])?;
                }
            }
            _ => {
                let name = text("Name");
                if let Some(id) = id().filter(|_| !name.is_empty()) {
                    self.count += self.add_game(id, name, text)?;
                }
            }
        }
        Ok(())
    }

    fn add_game<'f>(&mut self, id: i64, name: &str, text: impl Fn(&str) -> &'f str) -> anyhow::Result<usize> {
        let released: String = text("ReleaseDate").chars().take(10).collect();
        let year = match text("ReleaseYear") {
            "" => released.chars().take(4).collect(),
            year => year.to_owned(),
        };
        // Out of 5 there; 0 to 1 is the scale both sources share.
        let rating = text("CommunityRating").parse::<f64>().ok();
        let rating = rating.and_then(|rating| format!("{:.4}", rating / 5.0).parse::<f64>().ok());
        let genres: Vec<&str> =
            text("Genres").split(';').map(str::trim).filter(|genre| !genre.is_empty()).collect();
        Ok(self.game.execute(params![
            id,
            name,
            normalize(name),
            text("Platform"),
            year,
            compressed(text("Overview"))?,
            text("Developer"),
            text("Publisher"),
            genres.join("; "),
            text("MaxPlayers"),
            rating,
            text("CommunityRatingCount").parse::<i64>().ok(),
            text("ESRB"),
            released,
            i64::from(text("Cooperative").eq_ignore_ascii_case("true")),
            text("VideoURL"),
            text("WikipediaURL"),
        ])?)
    }
}

/// 172 550 of them, 103 MB of plain text.
fn compressed(text: &str) -> std::io::Result<Option<Vec<u8>>> {
    if text.is_empty() {
        return Ok(None);
    }
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    packed.write_all(text.as_bytes())?;
    packed.finish().map(Some)
}

type Fields = HashMap<String, String>;

/// Calls `each` with every element named in `kinds` and the text of its children. Two levels are all the
/// dump has under its root.
fn read_records(
    xml: impl BufRead,
    kinds: &[&str],
    each: &mut impl FnMut(&str, &Fields) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut reader = Reader::from_reader(xml);
    let mut buffer = Vec::new();
    let mut fields = Fields::new();
    let mut record: Option<String> = None;
    let mut field: Option<(String, String)> = None;
    let mut depth = 0_usize;
    loop {
        buffer.clear();
        let mut add = |text: &str| {
            if let Some((_, content)) = &mut field
                && content.len() + text.len() <= FIELD_BYTES
            {
                content.push_str(text);
            }
        };
        match reader.read_event_into(&mut buffer)? {
            // With the line ends an XML reader gives: the dump comes from Windows.
            Event::Text(text) => add(&text.xml10_content()),
            Event::CData(text) => add(&text.xml10_content()),
            Event::GeneralRef(name) => {
                let letter = name.resolve_char_ref()?;
                match &*name {
                    "amp" => add("&"),
                    "lt" => add("<"),
                    "gt" => add(">"),
                    "quot" => add("\""),
                    "apos" => add("'"),
                    _ => add(letter.unwrap_or(' ').encode_utf8(&mut [0; 4])),
                }
            }
            Event::Start(tag) => {
                depth += 1;
                let name = tag.name().as_ref().to_owned();
                match depth {
                    2 => record = Some(name).filter(|name| kinds.contains(&name.as_str())),
                    3 if record.is_some() => field = Some((name, String::new())),
                    _ => {}
                }
            }
            Event::End(_) => {
                match depth {
                    3 => fields.extend(field.take()),
                    2 => {
                        if let Some(kind) = record.take() {
                            each(&kind, &fields)?;
                        }
                        fields.clear();
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof if depth == 0 => return Ok(()),
            Event::Eof => bail!("the dump is cut"),
            _ => {}
        }
    }
}
