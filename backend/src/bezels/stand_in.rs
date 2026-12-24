//! The identity of a name, copied from `library/ids/names.rs` until that package is merged.
// ponytail: delete this file then, and let `library` give `identity`: its tests hold Python's own answers.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

const ARCHIVES: [&str; 3] = ["zip", "7z", "rar"];
/// `.lutris` is the longest one a pack declares.
const LONGEST_EXTENSION: usize = 6;
const MARKS: [char; 4] = [' ', '-', '_', '.'];
/// The second copy of a game of the PC pack.
const STORES: [&str; 3] = [" - steam", " - epic", " - gog"];

#[expect(clippy::unwrap_used, reason = "constant patterns, compiled by the tests")]
static ARTICLE_BEHIND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?),\s*(the|an|a|les|le|la|der|die|das|el)\b").unwrap());
#[expect(clippy::unwrap_used, reason = "constant patterns, compiled by the tests")]
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d+\b").unwrap());

/// `Meadow Quest (USA) [!]` without its tags, each replaced by `instead`. The brackets need not pair.
fn without_tags(text: &str, instead: &str) -> String {
    let (mut kept, mut left) = (String::new(), text);
    while let Some((before, tag)) = left.find(['(', '[']).map(|at| left.split_at(at)) {
        let Some(end) = tag.find([')', ']']) else { break };
        kept.push_str(before);
        kept.push_str(instead);
        left = tag.get(end + 1..).unwrap_or_default();
    }
    kept + left
}

/// The title inside a file name: `Meadow Quest (USA).nes.zip` gives `Meadow Quest`.
fn title_in(file_name: &str) -> String {
    let mut name = file_name;
    let mut extension = String::new();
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
        if extension.is_empty() || !is_archive {
            extension = suffix;
        }
        name = stem;
        if !is_archive {
            break;
        }
    }
    let title = without_tags(name, " ");
    // `fifa-19`: marks stand for blanks when there is no blank.
    let marks: &[char] = if title.trim().contains(' ') { &['_'] } else { &['-', '_', '.'] };
    let title = title.replace(marks, " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let title = title.trim_matches(MARKS);
    let store = STORES.iter().find(|store| extension == "url" && title.ends_with(*store));
    store.and_then(|store| title.strip_suffix(store)).unwrap_or(title).to_owned()
}

/// A title without accents, blanks, marks nor leading article: two spellings of a game give one text.
fn normalize(title: &str) -> String {
    let plain: String = title.nfkd().filter(|letter| canonical_combining_class(*letter) == 0).collect();
    let plain = without_tags(&plain.to_lowercase(), " ");
    let plain = ARTICLE_BEHIND.replace(&plain, "$2 $1");
    let plain = NUMBER.replace_all(&plain, |found: &Captures<'_>| {
        let digits = found[0].chars().map(ascii_digit).collect::<String>();
        let short = digits.trim_start_matches('0');
        if short.is_empty() { "0".to_owned() } else { short.to_owned() }
    });
    let mut plain = plain.into_owned();
    plain.retain(|letter| matches!(letter, 'a'..='z' | '0'..='9'));
    // In this order, and `anotherworld` does become `notherworld`: files are named so.
    let article = ["the", "a", "an"].into_iter().find_map(|article| plain.strip_prefix(article));
    article.map(str::to_owned).unwrap_or(plain)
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

/// The identity of a game that has nothing but its name. `None` when nothing is left of it: a file called
/// `.ini` would gather every such game.
pub fn identity(file_name: &str) -> Option<String> {
    Some(normalize(&title_in(file_name))).filter(|identity| !identity.is_empty())
}
