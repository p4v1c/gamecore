//! `emu/gamemedia/<system>/<game>/game.json`: all that is known about one game. Spec 03 §6.
//!
//! Files of the present editions are read, and what they hold is kept when they are written again.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use platform::files;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::{game::create_folder, kinds};
use crate::foundation::{paths::Paths, text};

const FILE: &str = "game.json";

/// Every key but `found` may be missing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub system: String,
    /// The path the game had, or its name. Never opened: a library moves.
    pub filename: String,
    pub key: String,
    pub found: bool,
    pub source: String,
    pub matched_by: String,
    /// A text from ScreenScraper, a number from LaunchBox.
    pub game_id: Value,
    pub scraped_at: String,
    /// The language of `meta`.
    pub lang: String,
    /// What the name said, and what was asked. For a person who looks for a fault.
    pub parsed: Value,
    pub meta: Meta,
    /// The answer of the Steam store, a miss included.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steam: Option<Value>,
    pub notes: Vec<String>,
    pub cached: bool,
    pub media: BTreeMap<String, Medium>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub negative_at: Option<String>,
    /// A source could not be asked: says nothing about the game, and is never written.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unreachable: bool,
    /// The sources that answered.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tiers_tried: Vec<String>,
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

/// The texts, whatever the source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    #[serde(deserialize_with = "text_or_null")]
    pub title: String,
    #[serde(deserialize_with = "text_or_null")]
    pub description: String,
    #[serde(deserialize_with = "text_or_null")]
    pub developer: String,
    #[serde(deserialize_with = "text_or_null")]
    pub publisher: String,
    #[serde(deserialize_with = "text_or_null")]
    pub released: String,
    pub genres: Vec<String>,
    /// `1-4`.
    #[serde(deserialize_with = "text_or_null")]
    pub players: String,
    /// 0 to 1.
    pub rating: Option<f64>,
    #[serde(deserialize_with = "text_or_null")]
    pub platform: String,
    #[serde(deserialize_with = "text_or_null")]
    pub year: String,
    /// As ScreenScraper wrote it.
    #[serde(deserialize_with = "text_or_null")]
    pub rating_20: String,
    pub classifications: BTreeMap<String, String>,
    #[serde(deserialize_with = "text_or_null")]
    pub esrb: String,
    pub rating_count: Option<i64>,
    pub coop: Option<bool>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub requirements: BTreeMap<String, String>,
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

/// One picture, clip or paper. It has a `file`, or a `url` to fetch it from, or it is `blank`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Medium {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Also of a file that was dropped: a clip known to be too large is not fetched again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deferred: bool,
    /// The sources only have a flat plate. Settled: never asked again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blank: bool,
    /// Never holds a key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(deserialize_with = "text_or_null")]
    pub region: String,
    #[serde(deserialize_with = "text_or_null")]
    pub category: String,
    #[serde(deserialize_with = "text_or_null")]
    pub kind: String,
    #[serde(deserialize_with = "text_or_null")]
    pub ss_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// `pending` and `failed` of the present editions among them.
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

fn text_or_null<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Value::deserialize(from).map(|value| text_of(&value))
}

/// A field of an answer, by its path (`/response/jeu`). Null for one that is not there.
pub fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    value.pointer(path).unwrap_or(&Value::Null)
}

/// The same, taken out of the answer.
pub fn taken(value: &mut Value, path: &str) -> Value {
    value.pointer_mut(path).map(Value::take).unwrap_or_default()
}

/// A text or a number as text; nothing for the rest.
pub fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

impl Manifest {
    /// `None`: there is none, or it is no manifest, and the game is searched again.
    pub fn read(folder: &Path) -> Option<Self> {
        let bytes = files::read_shared(&folder.join(FILE)).ok()?;
        let mut manifest: Self = match serde_json::from_slice(&bytes) {
            Ok(manifest) => manifest,
            Err(error) => {
                log::warn!("{}: {error}", folder.join(FILE).display());
                return None;
            }
        };
        let words = &mut manifest.matched_by;
        *words = in_english(words).to_owned();
        for (slug, medium) in &mut manifest.media {
            if medium.category.is_empty() || medium.kind.is_empty() {
                let (category, kind) = kinds::described(slug);
                medium.category = category.to_owned();
                medium.kind = kind.to_owned();
            }
        }
        Some(manifest)
    }

    pub fn write(&self, paths: &Paths, folder: &Path) -> io::Result<()> {
        create_folder(paths, folder)?;
        files::write_atomically(&folder.join(FILE), &serde_json::to_vec_pretty(self)?)
    }

    pub fn remove(folder: &Path) -> io::Result<()> {
        std::fs::remove_file(folder.join(FILE))
    }

    /// Whether it can be served as it is. A former failure is no answer for ever.
    pub fn is_complete(&self, folder: &Path, language: &str, sources: &[&str]) -> bool {
        if !self.found {
            return !has_unasked(&self.tiers_tried, sources);
        }
        self.lang == language && self.media.values().all(|medium| medium.is_settled(folder))
    }
}

impl Medium {
    pub fn path(&self, folder: &Path) -> Option<PathBuf> {
        // The name alone: a manifest may come from another PC.
        self.file.as_deref().map(|file| folder.join(text::base_name(file)))
    }

    pub fn has_url(&self) -> bool {
        self.url.as_ref().is_some_and(|url| !url.is_empty())
    }

    fn is_settled(&self, folder: &Path) -> bool {
        if self.blank || (self.deferred && self.has_url()) {
            return true;
        }
        let is_unfinished = ["pending", "failed"].iter().any(|key| {
            self.others.get(*key).is_some_and(|told| !matches!(told, Value::Bool(false) | Value::Null))
        });
        !is_unfinished && self.path(folder).is_some_and(|path| path.is_file())
    }
}

/// Whether one of `sources` has not said no. `gamemedia` is what the present editions wrote for both.
pub fn has_unasked(tried: &[String], sources: &[&str]) -> bool {
    let has = |name: &str| tried.iter().any(|tried| tried == name);
    let is_manifest_source = |name: &str| name != super::sources::thegamesdb::NAME;
    sources.iter().any(|source| !has(source) && !(is_manifest_source(source) && has("gamemedia")))
}

fn in_english(words: &str) -> &str {
    match words {
        "empreinte" => "hash",
        "nom" => "name",
        "empreinte (non vérifiable)" => "hash (unverifiable)",
        "nom (empreinte envoyée, non confirmée)" => "name (hash sent, not confirmed)",
        words => words,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SOURCES: &[&str] = &["screenscraper", "launchbox"];

    fn manifest(json: Value) -> Manifest {
        serde_json::from_value(json).unwrap()
    }

    // spec 03 R17
    #[test]
    fn a_picture_to_come_is_settled_and_a_lost_one_is_not() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("box-front.png"), "x").unwrap();
        for (medium, wanted) in [
            (json!({"deferred": true, "url": "https://x/y"}), true),
            (json!({"deferred": true, "url": ""}), false),
            (json!({"deferred": true}), false),
            (json!({"blank": true, "url": "https://x/y"}), true),
            (json!({"file": "box-front.png", "bytes": 1}), true),
            (json!({"file": "gone.png", "bytes": 1}), false),
            (json!({"pending": true}), false),
            (json!({"failed": "HTTP 500", "file": "box-front.png"}), false),
            (json!({}), false),
        ] {
            let found = manifest(json!({"found": true, "lang": "en", "media": {"a": medium}}));
            assert_eq!(found.is_complete(folder.path(), "en", SOURCES), wanted, "{medium}");
        }
    }

    // spec 03 R21
    #[test]
    fn another_language_asks_again() {
        let found = manifest(json!({"found": true, "lang": "fr"}));
        assert!(found.is_complete(Path::new(""), "fr", SOURCES));
        assert!(!found.is_complete(Path::new(""), "en", SOURCES));
    }

    #[test]
    fn a_refusal_stands_until_a_new_source_comes() {
        for (tried, wanted) in [
            (json!(["screenscraper", "launchbox"]), true),
            (json!(["gamemedia"]), true),
            (json!(["launchbox"]), false),
            (json!([]), false),
        ] {
            let refused = manifest(json!({"found": false, "tiers_tried": tried}));
            assert_eq!(refused.is_complete(Path::new(""), "en", SOURCES), wanted, "{tried}");
        }
        assert!(manifest(json!({"tiers_tried": []})).is_complete(Path::new(""), "en", &[]));
    }

    #[test]
    fn a_file_of_the_present_edition_loses_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let text = json!({"system": "nes", "found": true, "matched_by": "empreinte", "game_id": 12, "mine": [1],
            "parsed": {"title": "A"}, "meta": {"title": "A", "developer": null, "players": 2, "wiki_url": "w"},
            "media": {"box-front": {"file": "box-front.png", "bytes": 3, "url": "", "extra": 1}}});
        std::fs::write(folder.path().join(FILE), text.to_string()).unwrap();
        let read = Manifest::read(folder.path()).unwrap();
        assert_eq!((read.matched_by.as_str(), read.meta.players.as_str()), ("hash", "2"));
        assert_eq!(read.media["box-front"].category, "box");
        let written = serde_json::to_value(&read).unwrap();
        for (pointer, wanted) in [
            ("/mine", json!([1])),
            ("/game_id", json!(12)),
            ("/meta/wiki_url", json!("w")),
            ("/media/box-front/extra", json!(1)),
            ("/media/box-front/url", json!("")),
        ] {
            assert_eq!(written.pointer(pointer), Some(&wanted), "{pointer}");
        }
    }
}
