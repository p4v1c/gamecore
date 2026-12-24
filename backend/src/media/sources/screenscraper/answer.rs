//! One game as ScreenScraper describes it. Every field may be missing or null.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{client::without_keys, hashes::Hashes};
use crate::media::{
    kinds,
    manifest::{Meta, at, text_of},
    matching,
    sources::{Offer, year_of},
};

/// The regions to take a title, a date or a picture from, by the tag in the name of the file.
fn regions_for(tag: Option<&str>) -> &'static [&'static str] {
    match tag {
        Some("eu") => &["eu", "fr", "uk", "de", "sp", "it", "wor", "us", "jp", "ss"],
        Some("us") => &["us", "wor", "eu", "uk", "jp", "ss"],
        Some("jp") => &["jp", "wor", "us", "eu", "ss"],
        _ => &["wor", "eu", "us", "jp", "ss"],
    }
}

fn items<'a>(game: &'a Value, name: &str) -> &'a [Value] {
    game[name].as_array().map_or(&[], Vec::as_slice)
}

fn text(value: &Value) -> String {
    text_of(at(value, "/text"))
}

/// The first of `order` that has a text, else the first item.
fn pick<'a>(items: &[Value], key: &str, order: impl IntoIterator<Item = &'a str>) -> String {
    let find = |wanted: &str| {
        let item = items.iter().rev().find(|item| item[key].as_str() == Some(wanted));
        item.map(text).filter(|text| !text.is_empty())
    };
    order.into_iter().find_map(find).or_else(|| items.first().map(text)).unwrap_or_default()
}

pub fn meta(game: &Value, languages: &[String], tag: Option<&str>) -> Meta {
    let regions = || regions_for(tag).iter().copied();
    let in_words = |items: &[Value]| pick(items, "langue", languages.iter().map(String::as_str));
    let released = pick(items(game, "dates"), "region", regions());
    let genres = items(game, "genres").iter().map(|genre| in_words(items(genre, "noms")));
    let ages = items(game, "classifications").iter().map(|age| (text_of(at(age, "/type")), text(age)));
    let classifications: BTreeMap<String, String> = ages.filter(|(name, _)| !name.is_empty()).collect();
    let rating = text(at(game, "/note"));
    Meta {
        title: pick(items(game, "noms"), "region", regions()),
        description: in_words(items(game, "synopsis")),
        developer: text(at(game, "/developpeur")),
        publisher: text(at(game, "/editeur")),
        year: year_of(&released),
        released,
        genres: genres.filter(|genre| !genre.is_empty()).collect(),
        players: text(at(game, "/joueurs")),
        rating: from_twenty(&rating),
        rating_20: rating,
        platform: text(at(game, "/systeme")),
        esrb: classifications.get("ESRB").cloned().unwrap_or_default(),
        classifications,
        ..Meta::default()
    }
}

fn from_twenty(rating: &str) -> Option<f64> {
    let rating: f64 = rating.replace(',', ".").trim().parse().ok()?;
    let rating = (rating > 0.0).then(|| rating.min(20.0) / 20.0)?;
    format!("{rating:.3}").parse().ok()
}

/// One for a name of ours: of the best region, then the first.
pub fn media(game: &Value, tag: Option<&str>) -> Vec<Offer> {
    let regions = regions_for(tag);
    let mut found: BTreeMap<String, (usize, Offer)> = BTreeMap::new();
    for medium in items(game, "medias") {
        let (ss_type, url) = (text_of(at(medium, "/type")), text_of(at(medium, "/url")));
        if ss_type.is_empty() || url.is_empty() {
            continue;
        }
        let kind = kinds::of_screenscraper(&ss_type);
        let region = text_of(at(medium, "/region"));
        let rank = regions.iter().position(|known| *known == region).unwrap_or(regions.len());
        if found.get(&kind.slug).is_some_and(|(best, _)| *best <= rank) {
            continue;
        }
        let url = without_keys(&url);
        let offer =
            Offer { slug: kind.slug.clone(), url, region, category: kind.category, kind: kind.kind, ss_type };
        found.insert(kind.slug, (rank, offer));
    }
    found.into_values().map(|(_, offer)| offer).collect()
}

/// The closest of all its names to the one asked for.
pub fn score(game: &Value, asked: &str) -> f64 {
    let names = items(game, "noms").iter().map(|name| matching::score(asked, &text(name)));
    names.fold(0.0, f64::max)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Digest {
    /// The server gave one of ours back: it is this file.
    Confirmed,
    /// It gave none back.
    Unverifiable,
    /// It gave others back: it went by the name.
    Other,
}

pub fn digest(game: &Value, hashes: &Hashes) -> Digest {
    let rom = at(game, "/rom");
    let echoes = [("romcrc", &hashes.crc), ("rommd5", &hashes.md5), ("romsha1", &hashes.sha1)];
    let echoes = echoes.map(|(name, ours)| (text_of(&rom[name]).to_lowercase(), ours));
    let mut told = echoes.iter().filter(|(echo, _)| !echo.is_empty()).peekable();
    if told.peek().is_none() {
        return Digest::Unverifiable;
    }
    if told.any(|(echo, ours)| echo == *ours) { Digest::Confirmed } else { Digest::Other }
}
