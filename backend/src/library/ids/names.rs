//! What a file name says. The answers name settings files and covers that are on the players' disks: they
//! are Python's to the letter. Spec 02 §1.9.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

use crate::foundation::text;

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
pub fn without_tags(text: &str, instead: &str) -> String {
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
pub fn title_in(file_name: &str) -> String {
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
pub fn normalize(title: &str) -> String {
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

/// The folder of a game's pictures, under the one of its system.
pub fn media_key(file_name: &str) -> String {
    let name = text::stem(text::stem(file_name));
    let plain = name.nfkd().filter(char::is_ascii).collect::<String>().to_lowercase();
    let words = plain.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let key: String = words.collect::<Vec<_>>().join("-").chars().take(120).collect();
    if key.is_empty() { "unnamed".to_owned() } else { key }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_name_gives_python_s_identity() {
        for (name, wanted) in [
            ("Meadow Quest 2 - The Return (Europe) (Rev 1).nes", "meadowquest2thereturn"),
            ("game.nds.zip", "game"),
            ("Game v1.2.iso", "gamev12"),
            ("Legend of Zelda, The - Twilight Princess (USA).iso", "legendofzeldatwilightprincess"),
            ("Another World.sfc", "notherworld"),
            ("007 - Agent.iso", "7agent"),
            ("Half-Life 2 - steam.url", "halflife2"),
            ("Pokémon - Édition Rouge (France).gb", "pokemoneditionrouge"),
            ("٣ Arabic Digit.nes", "3arabicdigit"),
        ] {
            assert_eq!(identity(name).as_deref(), Some(wanted), "{name}");
        }
    }

    #[test]
    fn the_folder_of_pictures_keeps_its_name() {
        for (name, wanted) in [
            ("game.nds.zip", "game"),
            ("Pokémon - Édition Rouge (France).gb", "pokemon-edition-rouge-france"),
            ("Super Smash Bros. Melee.iso", "super-smash-bros"),
            ("ポケモン.gb", "unnamed"),
        ] {
            assert_eq!(media_key(name), wanted, "{name}");
        }
    }

    // spec 02 R35
    #[test]
    fn a_name_that_leaves_nothing_is_no_identity() {
        for name in ["(USA).nes", "ポケットモンスター 赤 (Japan).gb", "", "The.nes"] {
            assert_eq!(identity(name), None, "{name}");
        }
    }

    /// Every name Python was asked about, when `python-baseline` has brought its answers.
    #[test]
    fn python_s_recorded_answers_are_given() {
        let folder = std::env::var("GAMECORE_CONTRACT_DIR")
            .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../contract").to_owned());
        for (system, slashes) in [("linux", &['/'][..]), ("windows", &['/', '\\'][..])] {
            let Ok(text) = std::fs::read_to_string(format!("{folder}/name-rules/{system}.json")) else {
                eprintln!("no recorded answers for {system}");
                continue;
            };
            let answers: Value = serde_json::from_str(&text).unwrap();
            for row in answers["names"].as_array().unwrap() {
                let whole = row["name"].as_str().unwrap();
                // The library only gives the name of a file, never a path.
                let name = whole.rsplit(slashes).next().unwrap();
                if name == "." {
                    continue;
                }
                let ours = identity(name).unwrap_or_default();
                let is_store_url = system == "linux" && name.ends_with(".url") && name.contains(" - ");
                if !is_store_url {
                    assert_eq!(ours, row["id_from_name"].as_str().unwrap(), "{system}: {whole:?}");
                    assert_eq!(
                        title_in(name),
                        row["parse"]["title"].as_str().unwrap(),
                        "{system}: {whole:?}"
                    );
                }
                assert_eq!(normalize(whole), row["normalize"].as_str().unwrap(), "{system}: {whole:?}");
            }
        }
    }
}
