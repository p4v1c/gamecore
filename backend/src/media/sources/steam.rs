//! The Steam store: the box of a PC game, and what PC it needs. No key. Spec 03 §3.7.

use std::{collections::BTreeMap, path::Path};

use platform::files;
use regex::Regex;
use serde_json::{Value, json};

use crate::{
    App,
    foundation::{text, url::Url},
    media::{
        content::picture_suffix,
        manifest::{at, text_of},
        matching::{self, one_line},
        web::{self, Answer, Caller, Unreachable},
    },
};

const SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const DETAILS: &str = "https://store.steampowered.com/api/appdetails";
const ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const PICTURES: &str = "https://shared.steamstatic.com/store_item_assets/";
/// Longer does not fit one line of the printed panel.
const LONGEST: usize = 48;
const SHORTCUT_BYTES: u64 = 16384;

/// Our key, and how the shops begin the words for it.
const LABELS: [(&str, &[&str]); 5] = [
    ("os", &["os", "operating"]),
    ("cpu", &["processor", "cpu"]),
    ("ram", &["memory", "ram"]),
    ("gpu", &["graphics", "video", "gpu"]),
    ("disk", &["storage", "hard", "disk", "hdd"]),
];

// Ten digits at most: the longer id of a game added by hand is no app of the store.
pattern!(SHORTCUT, r"(?im)^URL=steam://rungameid/(\d{1,10})\s*$");
pattern!(ITEM, r"(?i)<li[^>]*>");
pattern!(HTML_TAG, r"<[^>]+>");
pattern!(ENTITY, r"&(?:#(\d+)|#[xX]([0-9a-fA-F]+)|(\w+));");
pattern!(ASIDE, r"\([^)]*\)");
pattern!(SIZE, r"(?i)\d+(?:[.,]\d+)?\s*[KMGT]B");
pattern!(OTHER_SYSTEM, r",|\s+or\s+");
pattern!(OTHER_PART, r"\s+or\s+|/|,|\s+\|\s+");

/// `None`: no entry of the store is that game.
pub fn find(app: &App, title: &str) -> Answer<u64> {
    let query = web::query([("term", title), ("l", "english"), ("cc", "US")]);
    let answer = web::json(app, &Url::new(format!("{SEARCH}?{query}")), Caller::Scraper)?;
    let items = at(&answer, "/items").as_array().map_or(&[][..], Vec::as_slice);
    let same = items.iter().find(|item| matching::is_same_game(title, &text_of(at(item, "/name"))));
    Ok(same.and_then(|item| at(item, "/id").as_u64()))
}

/// The box of the game behind a shortcut: its own number first, for Steam renames its games.
pub fn cover(app: &App, rom: &Path) -> Answer<Vec<u8>> {
    let id = match shortcut_id(rom) {
        Some(id) => id,
        None => {
            let name = rom.file_name().unwrap_or_default().to_string_lossy();
            let Some(id) = find(app, &matching::parse(&name).title)? else { return Ok(None) };
            id
        }
    };
    let asked = json!({
        "ids": [{"appid": id}],
        "context": {"language": "english", "country_code": "US"},
        "data_request": {"include_assets": true},
    });
    let query = web::query([("input_json", asked.to_string().as_str())]);
    let answer = web::json(app, &Url::new(format!("{ITEMS}?{query}")), Caller::Scraper)?;
    let assets = at(&answer, "/response/store_items/0/assets");
    let sizes = [text_of(at(assets, "/library_capsule_2x")), text_of(at(assets, "/library_capsule"))];
    let (Some(file), path) =
        (sizes.into_iter().find(|file| !file.is_empty()), text_of(at(assets, "/asset_url_format")))
    else {
        return Ok(None);
    };
    if path.is_empty() {
        return Ok(None);
    }
    let url = Url::new(format!("{PICTURES}{}", path.replace("${FILENAME}", &file)));
    Ok(web::page(app, &url, Caller::Scraper)?.filter(|bytes| picture_suffix(bytes).is_some()))
}

fn shortcut_id(rom: &Path) -> Option<u64> {
    let name = rom.file_name()?.to_string_lossy();
    let is_shortcut = text::suffix(&name).eq_ignore_ascii_case(".url");
    if !is_shortcut || rom.metadata().ok()?.len() >= SHORTCUT_BYTES {
        return None;
    }
    let content = files::read_shared(rom).ok()?;
    SHORTCUT.captures(&String::from_utf8_lossy(&content))?[1].parse().ok()
}

/// The least PC of a game of the store, by `os`, `cpu`, `ram`, `gpu` and `disk`. Nothing for a soundtrack.
pub fn requirements(app: &App, id: u64) -> Result<BTreeMap<String, String>, Unreachable> {
    let id = id.to_string();
    let query = web::query([("appids", id.as_str()), ("l", "english"), ("filters", "basic")]);
    let answer = web::json(app, &Url::new(format!("{DETAILS}?{query}")), Caller::Scraper)?;
    let entry = at(&answer, &format!("/{id}"));
    let is_game = at(entry, "/success") == &Value::Bool(true) && at(entry, "/data/type") == "game";
    if !is_game {
        return Ok(BTreeMap::new());
    }
    Ok(read_requirements(&text_of(at(entry, "/data/pc_requirements/minimum"))))
}

fn read_requirements(html: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for item in ITEM.split(html).skip(1) {
        let plain = HTML_TAG.replace_all(item, " ");
        let plain = one_line(&decoded(&plain));
        let Some((label, value)) = plain.split_once(':') else { continue };
        let label: String = label.to_lowercase().chars().filter(char::is_ascii_lowercase).collect();
        let is_ours = |(_, starts): &&(&str, &[&str])| starts.iter().any(|start| label.starts_with(start));
        let Some((key, _)) = LABELS.iter().filter(|(key, _)| !found.contains_key(*key)).find(is_ours) else {
            continue;
        };
        let short = shortened(key, value);
        if !short.is_empty() {
            found.insert((*key).to_owned(), short);
        }
    }
    found
}

fn decoded(text: &str) -> String {
    let letter = |found: &regex::Captures<'_>| {
        let code = found.get(1).and_then(|digits| digits.as_str().parse().ok());
        let code = code.or_else(|| u32::from_str_radix(found.get(2)?.as_str(), 16).ok());
        let named = found.get(3).and_then(|name| {
            Some(match name.as_str() {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "reg" => '®',
                "trade" => '™',
                "copy" => '©',
                _ => return None,
            })
        });
        code.and_then(char::from_u32).or(named).map_or_else(|| found[0].to_owned(), String::from)
    };
    ENTITY.replace_all(text, letter).into_owned()
}

/// One line that is read from a sofa: the first choice, no clock speed, no small print.
fn shortened(key: &str, value: &str) -> String {
    let value = value.replace(['™', '®', '©'], "");
    let value = ASIDE.replace_all(&value, " ");
    let first = |pattern: &Regex| pattern.split(&value).next().unwrap_or_default().to_owned();
    let size = SIZE.find(&value).filter(|_| matches!(key, "ram" | "disk"));
    let value = match (key, size) {
        (_, Some(size)) => size.as_str().to_owned(),
        ("os", _) => first(&OTHER_SYSTEM),
        _ => first(&OTHER_PART).split('@').next().unwrap_or_default().to_owned(),
    };
    let value = one_line(&value);
    let value = value.trim_matches([' ', '-', ',', ';']);
    if value.chars().count() <= LONGEST {
        return value.to_owned();
    }
    let cut: String = value.chars().take(LONGEST - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests;
