//! What a file name says about its game, and the text two titles are compared by.

use std::sync::LazyLock;

use regex::{Captures, Regex, RegexBuilder};
use serde::Serialize;
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

use super::tables;
use crate::foundation::text;

const ARCHIVES: [&str; 3] = ["zip", "7z", "rar"];
/// `.lutris` is the longest one a pack declares.
const LONGEST_EXTENSION: usize = 6;
/// Fewer letters than this cannot be searched for: "An.nes".
const SHORTEST_NAME: usize = 3;
const STORES: [&str; 3] = [" - steam", " - epic", " - gog"];

/// What stands beside the games without being one.
const SERVICE_NAMES: [&str; 12] = [
    ".gitkeep",
    ".gitignore",
    "desktop.ini",
    "thumbs.db",
    ".ds_store",
    "readme",
    "readme.txt",
    "readme.md",
    "covers",
    "media",
    "metadata",
    "manuals",
];
/// Not `md`: a Mega Drive game before it is a note.
const NO_GAMES: [&str; 17] = [
    "txt", "nfo", "dat", "xml", "json", "log", "sav", "srm", "state", "png", "jpg", "jpeg", "cfg", "ini",
    "db", "bak", "part",
];

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        #[expect(clippy::unwrap_used, reason = "a constant pattern, compiled by the tests")]
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

pattern!(TAG, r"[(\[]([^)\]]*)[)\]]");
pattern!(MARKS, r"[-_.]+");
pattern!(DISC, r"^(?:disc|disk|cd)\s*(\d+)$");
pattern!(REVISION, r"^(?:rev|v)\s*([\w.]+)$");
pattern!(ARTICLE_BEHIND, r"^(.*?),\s*(the|an|a|les|le|la|der|die|das|el)\b");
pattern!(NUMBER, r"\b\d+\b");

#[expect(clippy::unwrap_used, reason = "names of the table, compiled by the tests")]
static PLATFORM: LazyLock<Regex> = LazyLock::new(|| {
    let names: Vec<String> = tables::platform_names().into_iter().map(regex::escape).collect();
    RegexBuilder::new(&names.join("|")).case_insensitive(true).build().unwrap()
});

/// Written in the manifest under these names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ParsedName {
    pub source: String,
    pub title: String,
    pub ext: String,
    pub region: Option<&'static str>,
    pub languages: Vec<String>,
    pub disc: Option<u64>,
    pub revision: Option<String>,
    pub flags: Vec<String>,
    pub tags: Vec<String>,
    /// Short keys or names of LaunchBox, the likeliest first.
    pub systems: Vec<String>,
}

/// The file need not exist. `source` is a name, or the path of a game.
pub fn parse(source: &str) -> ParsedName {
    let (name, ext) = without_extensions(text::base_name(source));
    let tags: Vec<String> = TAG.captures_iter(name).map(|tag| tag[1].trim().to_owned()).collect();
    let mut parsed = ParsedName {
        source: source.to_owned(),
        title: title_of(name, &ext),
        systems: tables::consoles_of(&ext).iter().map(|key| (*key).to_owned()).collect(),
        ext,
        tags,
        ..ParsedName::default()
    };
    for tag in parsed.tags.clone() {
        read_tag(&mut parsed, tag);
    }
    parsed
}

/// `game.nds.zip` is a `nds`.
fn without_extensions(mut name: &str) -> (&str, String) {
    let mut ext = String::new();
    for _ in 0..2 {
        let Some((stem, suffix)) = name.rsplit_once('.') else { break };
        let is_extension = !suffix.is_empty()
            && suffix.chars().count() <= LONGEST_EXTENSION
            && suffix.chars().all(char::is_alphanumeric);
        if !is_extension {
            break;
        }
        let suffix = suffix.to_lowercase();
        let is_archive = ARCHIVES.contains(&suffix.as_str());
        if ext.is_empty() || !is_archive {
            ext = suffix;
        }
        name = stem;
        if !is_archive {
            break;
        }
    }
    (name, ext)
}

fn title_of(name: &str, ext: &str) -> String {
    let title = TAG.replace_all(name, " ");
    let title = if title.trim().contains(' ') {
        title.replace('_', " ")
    } else {
        // `fifa-19`: marks stand for blanks when there is none.
        MARKS.replace_all(&title, " ").into_owned()
    };
    let title = one_line(&title);
    let title = title.trim_matches([' ', '-', '_', '.']);
    // The second copy of a game of the PC pack.
    let store = STORES.iter().find(|store| ext == "url" && title.ends_with(*store));
    store.and_then(|store| title.strip_suffix(store)).unwrap_or(title).to_owned()
}

fn read_tag(parsed: &mut ParsedName, tag: String) {
    let low = tag.to_lowercase();
    let parts: Vec<&str> = low.split([',', '+']).map(str::trim).filter(|part| !part.is_empty()).collect();
    let region = parsed.region.is_none();
    let found = |found: Option<Captures<'_>>| found.map(|found| found[1].to_owned());
    if let Some(disc) = found(DISC.captures(&low)) {
        parsed.disc = plain_number(&disc).parse().ok();
    } else if let Some(revision) = found(REVISION.captures(&low)) {
        parsed.revision = Some(revision);
    } else if let Some(name) = tables::region_of(&low).filter(|_| region) {
        parsed.region = Some(name);
    } else if !parts.is_empty() && parts.iter().all(|part| tables::is_language(part)) {
        parsed.languages.extend(parts.into_iter().map(str::to_owned));
    } else if let Some(name) = parts.iter().find_map(|part| tables::region_of(part)).filter(|_| region) {
        parsed.region = Some(name);
    } else if !tag.is_empty() {
        parsed.flags.push(tag);
    }
}

/// A title without its tags, trimmed. Blanks inside stay as they are.
pub fn without_tags(name: &str) -> String {
    TAG.replace_all(name, "").trim().to_owned()
}

/// A title without accents, blanks, marks nor leading article. Baked into the index on the players' disks.
pub fn normalize(title: &str) -> String {
    let plain: String = title.nfkd().filter(|letter| canonical_combining_class(*letter) == 0).collect();
    let plain = plain.to_lowercase();
    let plain = TAG.replace_all(&plain, " ");
    let plain = ARTICLE_BEHIND.replace(&plain, "$2 $1");
    let plain = NUMBER.replace_all(&plain, |found: &Captures<'_>| plain_number(&found[0]));
    let mut plain = plain.into_owned();
    plain.retain(|letter| matches!(letter, 'a'..='z' | '0'..='9'));
    // `anotherworld` does become `notherworld`: both sides do it, and the index holds it so.
    let article = ["the", "a", "an"].into_iter().find_map(|article| plain.strip_prefix(article));
    article.map(str::to_owned).unwrap_or(plain)
}

/// In ASCII digits, without zeros in front.
fn plain_number(digits: &str) -> String {
    let digits: String = digits.chars().map(ascii_digit).collect();
    let short = digits.trim_start_matches('0');
    if short.is_empty() { "0".to_owned() } else { short.to_owned() }
}

/// The digits of every script stand in Unicode ten by ten, zero first.
fn ascii_digit(digit: char) -> char {
    if digit.is_ascii() {
        return digit;
    }
    let is_digit =
        |code: u32| char::from_u32(code).is_some_and(|other| NUMBER.is_match(other.encode_utf8(&mut [0; 4])));
    let before = (1..10).take_while(|back| is_digit(u32::from(digit).saturating_sub(*back))).count();
    char::from_digit(before as u32, 10).unwrap_or('0')
}

/// `FIFA 22 Nintendo Switch Legacy Edition.nsp` without its console, for a second search. `None`: there is
/// nothing to drop, or nothing would be left. Full names only: "wii" belongs to "Mario Kart Wii".
pub fn without_platform(name: &str) -> Option<String> {
    let (base, ext) = name.rsplit_once('.').map_or((name, None), |(base, ext)| (base, Some(ext)));
    let reduced = PLATFORM.replace_all(base, " ");
    if reduced == base {
        return None;
    }
    let reduced = one_line(&reduced);
    let reduced = reduced.trim_matches([' ', '-', '_']);
    if !reduced.bytes().any(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext.map_or(reduced.to_owned(), |ext| format!("{reduced}.{ext}")))
}

/// Why this name of the games' folder is no game. `.gitkeep` was once found to be "The Keep".
pub fn refusal(name: &str) -> Option<String> {
    if name.is_empty() || name.starts_with('.') {
        return Some("hidden file".to_owned());
    }
    if SERVICE_NAMES.contains(&name.to_lowercase().as_str()) {
        return Some("service file".to_owned());
    }
    let suffix = text::suffix(name).to_lowercase();
    let ext = suffix.trim_start_matches('.');
    if NO_GAMES.contains(&ext) {
        return Some(format!("unplayable extension (.{ext})"));
    }
    let letters: Vec<char> = text::stem(name).chars().filter(|letter| letter.is_alphanumeric()).collect();
    // Two signs are a whole title in Japanese.
    let is_short = letters.len() < SHORTEST_NAME && letters.iter().all(char::is_ascii);
    is_short.then(|| "name too short".to_owned())
}

/// Every run of blanks becomes one.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
