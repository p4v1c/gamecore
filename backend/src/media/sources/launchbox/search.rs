//! Finds one game in the index. Spec 03 §4.7.

use std::io::Read;

use flate2::read::ZlibDecoder;
use rusqlite::{Connection, Result, Row, params_from_iter, types::ValueRef};
use serde_json::{Value, json};

use super::{NAME, open};
use crate::{
    App,
    media::{
        kinds,
        manifest::Meta,
        matching::{can_exceed, normalize, numbers_in, platform_name, ratio},
        sources::{Hit, Offer, Question, year_of},
        web::{self, Answer, Unreachable},
    },
};

const PICTURES: &str = "https://images.launchbox-app.com/";
/// A theme shows a row of these.
const GAMEPLAY: &str = "screenshot-gameplay";
const GAMEPLAY_SHOTS: usize = 3;
/// Candidates share this many first letters.
const PREFIX: usize = 4;
/// Shorter, it is the name of a series: "Zelda".
const SHORTEST_BEFORE_SUBTITLE: usize = 6;
/// More text than any synopsis: a damaged row must not fill the memory.
const OVERVIEW_BYTES: u64 = 1 << 20;

struct Candidate {
    id: i64,
    name: String,
    norm: String,
    platform: String,
}

pub fn search(app: &App, question: &Question) -> Answer<Hit> {
    let index = open(&app.paths.media_index()).ok_or_else(|| Unreachable("no usable index".into()))?;
    search_in(&index, question).map_err(|error| Unreachable(error.to_string()))
}

fn search_in(index: &Connection, question: &Question) -> Result<Option<Hit>> {
    let Some((id, score)) = find(index, question)? else { return Ok(None) };
    let (platform, meta) = details(index, id)?;
    Ok(Some(Hit {
        source: NAME,
        game_id: json!(id),
        matched_by: format!("name ({:.0}%)", score * 100.0),
        meta: Meta { platform, ..meta },
        media: pictures(index, id, question.parsed.region)?,
    }))
}

fn find(index: &Connection, question: &Question) -> Result<Option<(i64, f64)>> {
    let title = question.title();
    let target = normalize(title);
    if target.is_empty() {
        return Ok(None);
    }
    let platforms = platforms_of(question);
    let ask = |condition: &str, given: &[&str]| candidates(index, condition, given, &platforms);
    let mut same = ask("norm = ?", &[&target])?;
    if same.is_empty() {
        same = ask("id IN (SELECT gid FROM alts WHERE norm = ?)", &[&target])?;
    }
    let rank = |found: &Candidate| {
        (platforms.iter().position(|name| *name == found.platform).unwrap_or(usize::MAX), found.id)
    };
    if let Some(found) = same.iter().min_by_key(|found| rank(found)) {
        return Ok(Some((found.id, 1.0)));
    }
    // The short name of an arcade board is a code: near another title, it is still another game.
    if platforms.contains(&"Arcade") && !title.trim().contains(' ') {
        return Ok(None);
    }
    let numbers = numbers_in(title);
    // An index holds letters and digits only: `{` comes right after `z`.
    let mut near = Vec::new();
    if let Some(prefix) = target.get(..PREFIX) {
        near = ask("norm >= ? AND norm < ?", &[prefix, &format!("{prefix}{{")])?;
    }
    if near.is_empty() {
        near = ask("1 = 1", &[])?;
    }
    let mut best: Option<(i64, f64)> = None;
    for candidate in &near {
        let least = best.map_or(0.0, |(_, score)| score);
        if !can_exceed(&target, &candidate.norm, least) {
            continue;
        }
        let score = ratio(&target, &candidate.norm);
        // Another episode is another game, whatever the likeness.
        if score > least && numbers_in(&candidate.name) == numbers {
            best = Some((candidate.id, score));
        }
    }
    if best.is_some_and(|(_, score)| score >= question.cutoff) {
        return Ok(best);
    }
    if target.len() < SHORTEST_BEFORE_SUBTITLE {
        return Ok(None);
    }
    let longer = ask("norm >= ? AND norm < ?", &[&target, &format!("{target}{{")])?;
    let mut longer = longer
        .iter()
        .filter(|found| is_title_before_subtitle(&found.name, &target) && numbers_in(&found.name) == numbers);
    // Several: ours is the name of a series.
    Ok(longer.next().filter(|_| longer.next().is_none()).map(|found| (found.id, 1.0)))
}

/// Empty: every console. A game of a virtual console is filed under the one it was made for.
fn platforms_of(question: &Question) -> Vec<&str> {
    let is_virtual = |tag: &String| {
        let tag = tag.to_lowercase();
        tag.contains("virtual console") || tag.contains("console virtuelle")
    };
    if question.parsed.tags.iter().any(is_virtual) {
        return Vec::new();
    }
    question.platforms.iter().map(|name| platform_name(name)).collect()
}

fn candidates(
    index: &Connection,
    condition: &str,
    given: &[&str],
    platforms: &[&str],
) -> Result<Vec<Candidate>> {
    let mut sql = format!("SELECT id, name, norm, platform FROM games WHERE {condition}");
    if !platforms.is_empty() {
        sql += &format!(" AND platform IN ({})", vec!["?"; platforms.len()].join(","));
    }
    sql += " ORDER BY id";
    let row = |row: &Row<'_>| {
        Ok(Candidate { id: row.get(0)?, name: row.get(1)?, norm: row.get(2)?, platform: row.get(3)? })
    };
    index.prepare_cached(&sql)?.query_map(params_from_iter(given.iter().chain(platforms)), row)?.collect()
}

/// "FIFA 19: Legacy Edition" for `fifa19`, not "Mario Party Superstars" for `marioparty`.
fn is_title_before_subtitle(name: &str, target: &str) -> bool {
    let colon = name.find(':').map(|at| (at, 1));
    let dash = name.find(" - ").map(|at| (at, 3));
    let Some((at, length)) = [colon, dash].into_iter().flatten().min() else { return false };
    let (title, subtitle) = (name.get(..at), name.get(at + length..));
    subtitle.is_some_and(|text| !text.trim().is_empty())
        && title.is_some_and(|text| normalize(text) == target)
}

fn details(index: &Connection, id: i64) -> Result<(String, Meta)> {
    let sql = "SELECT name, platform, year, overview, developer, publisher, genres, players, rating,
        rating_count, esrb, released, coop, video_url, wiki_url FROM games WHERE id = ?";
    index.query_row(sql, [id], |row| {
        let text = |column: &str| row.get::<_, Option<String>>(column).map(Option::unwrap_or_default);
        let esrb = text("esrb")?;
        let released = text("released")?;
        let released = if released.is_empty() { text("year")? } else { released };
        let genres = text("genres")?;
        let mut meta = Meta {
            title: text("name")?,
            description: overview(row.get_ref("overview")?),
            developer: text("developer")?,
            publisher: text("publisher")?,
            year: year_of(&released),
            released,
            genres: genres
                .split(';')
                .map(str::trim)
                .filter(|genre| !genre.is_empty())
                .map(str::to_owned)
                .collect(),
            players: text("players")?,
            rating: row.get("rating")?,
            rating_count: row.get("rating_count")?,
            coop: Some(row.get::<_, Option<i64>>("coop")?.is_some_and(|coop| coop != 0)),
            ..Meta::default()
        };
        if !esrb.is_empty() {
            meta.classifications.insert("ESRB".to_owned(), esrb.clone());
        }
        meta.esrb = esrb;
        for column in ["video_url", "wiki_url"] {
            let url = text(column)?;
            if !url.is_empty() {
                meta.others.insert(column.to_owned(), Value::String(url));
            }
        }
        Ok((text("platform")?, meta))
    })
}

/// Compressed, or plain in an index made some other way.
fn overview(value: ValueRef<'_>) -> String {
    let bytes = match value {
        ValueRef::Blob(bytes) | ValueRef::Text(bytes) => bytes,
        _ => return String::new(),
    };
    let mut text = Vec::new();
    let read = ZlibDecoder::new(bytes).take(OVERVIEW_BYTES).read_to_end(&mut text);
    String::from_utf8_lossy(if read.is_ok() { &text } else { bytes }).into_owned()
}

fn regions_for(tag: Option<&str>) -> &'static [&'static str] {
    match tag {
        Some("eu") => &[
            "Europe",
            "United Kingdom",
            "France",
            "Germany",
            "Spain",
            "Italy",
            "World",
            "North America",
            "United States",
            "Japan",
        ],
        Some("us") => &["North America", "United States", "World", "Europe", "United Kingdom", "Japan"],
        Some("jp") => &["Japan", "World", "North America", "United States", "Europe"],
        _ => &["World", "Europe", "North America", "United States", "Japan"],
    }
}

/// The one of the best region for each type, and two more scenes of the game.
fn pictures(index: &Connection, id: i64, tag: Option<&str>) -> Result<Vec<Offer>> {
    let regions = regions_for(tag);
    let mut query =
        index.prepare("SELECT type, region, filename FROM images WHERE gid = ? ORDER BY rowid")?;
    let rows = query.query_map([id], |row| {
        let region: String = row.get(1)?;
        let rank = regions.iter().position(|known| *known == region).unwrap_or(regions.len());
        Ok((rank, row.get::<_, String>(0)?, row.get::<_, String>(2)?))
    })?;
    let mut rows: Vec<(usize, String, String)> = rows.collect::<Result<_>>()?;
    rows.sort_by_key(|(rank, ..)| *rank);
    let mut offers: Vec<Offer> = Vec::new();
    for (_, type_, file) in rows {
        let kind = kinds::of_launchbox(&type_);
        let has = |slug: &str| offers.iter().any(|offer| offer.slug == slug);
        let slug = if !has(&kind.slug) {
            Some(kind.slug.clone())
        } else if kind.slug == GAMEPLAY {
            (2..=GAMEPLAY_SHOTS).map(|number| format!("{GAMEPLAY}-{number}")).find(|slug| !has(slug))
        } else {
            None
        };
        if let Some(slug) = slug.filter(|slug| !slug.is_empty()) {
            let url = format!("{PICTURES}{}", web::encoded_path(&file));
            offers.push(Offer { slug, url, category: kind.category, kind: kind.kind, ..Offer::default() });
        }
    }
    Ok(offers)
}
