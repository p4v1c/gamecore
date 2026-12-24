//! Episode numbers: what tells "Choplifter III" from "Choplifter II", which a likeness finds negligible.

const ROMAN: [&str; 12] = ["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii"];

/// In their order, Arabic and Roman alike. `i` is a letter.
pub fn numbers_in(title: &str) -> Vec<u64> {
    let title = title.to_lowercase();
    let words = title.split(|letter: char| !matches!(letter, 'a'..='z' | '0'..='9'));
    words.filter_map(number).collect()
}

fn number(word: &str) -> Option<u64> {
    if !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(word.parse().unwrap_or(u64::MAX));
    }
    ROMAN.iter().position(|roman| *roman == word).map(|at| at as u64 + 2)
}
