//! Text rules that must give what Python gave: names and dates made with them are on the players' disks.

use std::sync::LazyLock;

use jiff::{Timestamp, tz::TimeZone};
use regex::Regex;

/// Python's `Path(name).suffix`: from the last dot, unless it is the first or the last character.
pub fn suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at + 1 < name.len() && !name.get(..at).unwrap_or_default().is_empty() => {
            name.get(at..).unwrap_or_default()
        }
        _ => "",
    }
}

/// Python's `Path(name).stem`: the name without that suffix. Never `Path::file_stem`, which cuts `Dr. Mario.`.
pub fn stem(name: &str) -> &str {
    name.strip_suffix(suffix(name)).unwrap_or(name)
}

/// The last component of a path written with either slash.
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A number in the digits of any script, in ASCII and without zeros in front.
pub fn plain_number(digits: &str) -> String {
    let digits: String = digits.chars().map(ascii_digit).collect();
    let short = digits.trim_start_matches('0');
    if short.is_empty() { "0".to_owned() } else { short.to_owned() }
}

#[expect(clippy::unwrap_used, reason = "a constant pattern, compiled by the tests")]
static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d$").unwrap());

/// The digits of every script stand in Unicode ten by ten, zero first.
fn ascii_digit(digit: char) -> char {
    if digit.is_ascii() {
        return digit;
    }
    let is_digit =
        |code: u32| char::from_u32(code).is_some_and(|other| DIGIT.is_match(other.encode_utf8(&mut [0; 4])));
    let before = (1..10).take_while(|back| is_digit(u32::from(digit).saturating_sub(*back))).count();
    char::from_digit(before as u32, 10).unwrap_or('0')
}

/// Whether Windows would look for this path on another PC, and send it the player's password: `\\pc`, with
/// either slash, or `\??\UNC\pc`.
pub fn is_network_path(path: &str) -> bool {
    let path = path.replace('\\', "/");
    path.starts_with("//") || path.starts_with("/??")
}

/// A date as the playtime tables hold it. They are compared as text, so the shape never changes:
/// `2026-12-24T00:12:33.123456+00:00`, without the fraction when it is zero.
pub fn utc_text(at: Timestamp) -> String {
    let fraction = if at.subsec_microsecond() == 0 && at.subsec_millisecond() == 0 { "" } else { "%.6f" };
    at.to_zoned_datetime(TimeZone::UTC).strftime(&format!("%Y-%m-%dT%H:%M:%S{fraction}+00:00")).to_string()
}

/// `1.5 MiB`: 1024-based, one decimal, bytes without.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64;
    let mut shown = "";
    for unit in UNITS {
        size /= 1024.0;
        shown = unit;
        if size < 1024.0 {
            break;
        }
    }
    format!("{size:.1} {shown}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers of Python 3.12.
    #[test]
    fn stems_and_suffixes_are_python_s() {
        for (name, wanted_stem, wanted_suffix) in [
            ("Zelda.nes", "Zelda", ".nes"),
            ("Game.tar.gz", "Game.tar", ".gz"),
            ("Dr. Mario.", "Dr. Mario.", ""),
            (".hidden", ".hidden", ""),
            ("no suffix", "no suffix", ""),
            ("Pokémon.gb", "Pokémon", ".gb"),
            ("", "", ""),
        ] {
            assert_eq!((stem(name), suffix(name)), (wanted_stem, wanted_suffix), "{name:?}");
        }
    }

    #[test]
    fn another_pc_is_known_by_its_path() {
        for path in [r"\\pc\a", "//pc/a", r"\/pc\a", r"/\pc/a", r"\??\UNC\pc\a"] {
            assert!(is_network_path(path), "{path}");
        }
        for path in ["/pc/a", r"C:\a", r"\a", "", "?"] {
            assert!(!is_network_path(path), "{path}");
        }
    }

    #[test]
    fn a_date_is_written_as_python_writes_it() {
        let at = |text: &str| utc_text(text.parse().unwrap());
        assert_eq!(at("2026-12-24T00:12:33.123456Z"), "2026-12-24T00:12:33.123456+00:00");
        assert_eq!(at("2026-12-24T00:12:33.5Z"), "2026-12-24T00:12:33.500000+00:00");
        assert_eq!(at("2026-12-24T00:12:33Z"), "2026-12-24T00:12:33+00:00");
    }

    #[test]
    fn sizes_count_by_1024() {
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1536), "1.5 KiB");
        assert_eq!(size_text(5 << 40), "5.0 TiB");
        assert_eq!(size_text(5000 << 40), "5000.0 TiB");
    }
}
