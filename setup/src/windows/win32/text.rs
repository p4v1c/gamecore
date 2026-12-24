//! Texts as Windows takes them: UTF-16, with a zero at the end.

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Up to its zero, when it has one.
pub fn from_wide(letters: &[u16]) -> String {
    String::from_utf16_lossy(letters.split(|letter| *letter == 0).next().unwrap_or_default())
}
