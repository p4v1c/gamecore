//! Which game a name means. The rules are Python's to the letter: thresholds were measured with them, and
//! the index on the players' disks holds their answers. Spec 03 §4.

mod names;
mod numbers;
mod ratio;
mod tables;

pub use names::{ParsedName, normalize, one_line, parse, refusal, without_platform, without_tags};
pub use numbers::numbers_in;
pub use ratio::{can_exceed, ratio};
pub use tables::platform_name;

/// From here on a title is taken without looking further. Two games of a series are at 0.91.
pub const NAME_ACCEPT: f64 = 0.95;

/// How close `candidate` is to the title asked for. The order matters.
pub fn score(asked: &str, candidate: &str) -> f64 {
    let plain = normalize(asked);
    if plain.is_empty() {
        // Not one Latin letter, and the index cannot know it: the letters themselves are compared.
        let (asked, candidate) = (letters(asked), letters(candidate));
        return if asked.is_empty() { 0.0 } else { ratio(&asked, &candidate) };
    }
    ratio(&plain, &normalize(candidate))
}

fn letters(title: &str) -> String {
    without_tags(title).to_lowercase().chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// Whether a title has nothing the rules above can compare: a likeness then proves nothing.
pub fn is_unreadable(title: &str) -> bool {
    normalize(title).is_empty()
}

/// Whether a shop or a database means the same game: "Grand Theft Auto V" is at 0.97 of "IV".
pub fn is_same_game(asked: &str, candidate: &str) -> bool {
    let candidate = candidate.replace(['™', '®', '©'], "");
    score(asked, &candidate) >= NAME_ACCEPT && numbers_in(asked) == numbers_in(&candidate)
}

#[cfg(test)]
mod tests;
