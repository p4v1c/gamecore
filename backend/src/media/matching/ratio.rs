//! `difflib.SequenceMatcher(None, a, b).ratio()`. An edit distance is not equivalent.

use std::collections::HashMap;

/// From this length on, Python ignores the letters of `b` that come too often.
const LONG: usize = 200;

/// 2M/T: M letters in common blocks, T letters in all. 1.0 for two empty texts.
pub fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let matched = matched_letters(&a, &b, &popular_in(&b));
    2.0 * matched as f64 / (a.len() + b.len()) as f64
}

/// Whether `ratio` can be above `least`, by the lengths alone.
pub fn can_exceed(a: &str, b: &str, least: f64) -> bool {
    let (a, b) = (a.chars().count(), b.chars().count());
    a + b == 0 || 2.0 * a.min(b) as f64 / (a + b) as f64 > least
}

fn popular_in(b: &[char]) -> Vec<char> {
    if b.len() < LONG {
        return Vec::new();
    }
    let mut counts = HashMap::new();
    for letter in b {
        *counts.entry(*letter).or_insert(0) += 1;
    }
    counts.into_iter().filter(|(_, count)| *count > b.len() / 100 + 1).map(|(letter, _)| letter).collect()
}

/// The longest common block, then the same on its left and on its right.
fn matched_letters(a: &[char], b: &[char], popular: &[char]) -> usize {
    let mut left = vec![(a, b)];
    let mut matched = 0;
    while let Some((a, b)) = left.pop() {
        let (at_a, at_b, size) = longest_block(a, b, popular);
        if size == 0 {
            continue;
        }
        matched += size;
        let before = (a.get(..at_a), b.get(..at_b));
        let after = (a.get(at_a + size..), b.get(at_b + size..));
        for (a, b) in [before, after] {
            left.push((a.unwrap_or_default(), b.unwrap_or_default()));
        }
    }
    matched
}

/// The earliest in `a`, then the earliest in `b`, of the longest ones.
fn longest_block(a: &[char], b: &[char], popular: &[char]) -> (usize, usize, usize) {
    let (mut at_a, mut at_b, mut size) = (0, 0, 0);
    // How long the block is that ends at each letter of `b`, for the letter of `a` before.
    let mut ends = vec![0_usize; b.len()];
    for (i, letter) in a.iter().enumerate() {
        let mut before = 0;
        for (j, (other, end)) in b.iter().zip(ends.iter_mut()).enumerate() {
            let length = if letter == other && !popular.contains(other) { before + 1 } else { 0 };
            before = std::mem::replace(end, length);
            if length > size {
                (at_a, at_b, size) = (i + 1 - length, j + 1 - length, length);
            }
        }
    }
    // Letters that come too often start no block, but they lengthen one.
    while at_a > 0 && at_b > 0 && a.get(at_a - 1) == b.get(at_b - 1) {
        (at_a, at_b, size) = (at_a - 1, at_b - 1, size + 1);
    }
    while a.get(at_a + size).is_some() && a.get(at_a + size) == b.get(at_b + size) {
        size += 1;
    }
    (at_a, at_b, size)
}
