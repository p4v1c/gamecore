//! The settings of RPCS3, in the one form of YAML it writes: two spaces for each level, `Key: value`, and a
//! list here and there. Anything else is refused, never guessed.
//!
//! Changed line by line: the order, the comments and the keys an older RPCS3 left are the player's.

use std::{collections::BTreeMap, iter};

/// `["Video", "Vulkan", "Adapter"]`.
pub type Key = Vec<String>;
/// As RPCS3 compares them: texts, without their quotes.
pub type Values = BTreeMap<Key, String>;

struct Line<'a> {
    depth: usize,
    key: String,
    /// Up to the `:`, as it is written.
    head: &'a str,
    /// `None`: it holds other keys, a list, or nothing.
    value: Option<String>,
}

/// `None`: not of that form. `Some(None)`: a line without a key.
fn read_line(line: &str) -> Option<Option<Line<'_>>> {
    let text = line.trim_start_matches(' ');
    if matches!(text.trim(), "" | "[]" | "{}") || text.starts_with('#') || text.starts_with("- ") {
        return Some(None);
    }
    let spaces = line.len() - text.len();
    let (key, rest) = match text.chars().next()? {
        quote @ ('"' | '\'') => {
            let end = text.get(1..)?.find(quote)? + 2;
            (scalar(text.get(..end)?)?, text.get(end..)?.strip_prefix(':')?)
        }
        sign if "[]{}&*!|>%@`?-,".contains(sign) => return None,
        _ => match text.split_once(": ") {
            Some((key, rest)) => (key.to_owned(), rest),
            None => (text.trim_end().strip_suffix(':')?.to_owned(), ""),
        },
    };
    let value = match rest.trim() {
        "" | "{}" | "[]" => None,
        written => Some(scalar(written)?),
    };
    let head = line.get(..line.len() - rest.len())?.trim_end();
    spaces.is_multiple_of(2).then_some(Some(Line { depth: spaces / 2, key, head, value }))
}

fn scalar(written: &str) -> Option<String> {
    match written.chars().next()? {
        '"' => serde_json::from_str(written).ok(),
        '\'' => {
            let inside = written.strip_prefix('\'')?.strip_suffix('\'')?.replace("''", "\0");
            (!inside.contains('\'')).then(|| inside.replace('\0', "'"))
        }
        sign if "[]{}&*!|>%@`,#".contains(sign) => None,
        _ => Some(written.split(" #").next()?.trim_end().to_owned()),
    }
}

/// Every setting. `None`: RPCS3 did not write this text.
pub fn values(text: &str) -> Option<Values> {
    let (mut found, mut above) = (Values::new(), Key::new());
    for line in text.lines() {
        let Some(Line { depth, key, value, .. }) = read_line(line)? else { continue };
        // Deeper than one level below the last key, or below one that has a value.
        if depth > above.len() || (depth > 0 && found.contains_key(above.get(..depth)?)) {
            return None;
        }
        above.truncate(depth);
        above.push(key);
        if let Some(value) = value {
            found.insert(above.clone(), value);
        }
    }
    Some(found)
}

/// Bare, as RPCS3 saves it, and quoted where YAML would read something else: a bare Null is nothing at all,
/// not the device of that name.
fn spelled(value: &str) -> String {
    let is_plain = |sign: char| sign.is_alphanumeric() || " _.-()&".contains(sign);
    let is_bare = value.chars().all(is_plain)
        && value.starts_with(|first: char| first.is_alphanumeric())
        && !value.ends_with(' ')
        && !value.eq_ignore_ascii_case("null");
    if is_bare { value.to_owned() } else { serde_json::Value::from(value).to_string() }
}

/// The text with one setting changed, or added at the end of its section.
pub fn with(text: &str, key: &[String], value: &str) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let (mut from, mut until) = (0, lines.len());
    for (depth, name) in key.iter().enumerate() {
        let part = lines.iter().enumerate().take(until).skip(from);
        let mut keys = part.filter_map(|(at, line)| Some((at, read_line(line)??)));
        let found = keys.find(|(_, line)| line.depth == depth && line.key == *name);
        let Some((at, line)) = found else {
            let is_blank = |line: &&String| line.trim().is_empty();
            let blank = lines.iter().take(until).skip(from).rev().take_while(is_blank).count();
            let missing = key.iter().enumerate().skip(depth);
            let new = missing.map(|(depth, name)| {
                let end = if depth + 1 == key.len() { format!(" {}", spelled(value)) } else { String::new() };
                format!("{}{}:{end}", "  ".repeat(depth), spelled(name))
            });
            let at = until - blank;
            lines.splice(at..at, new.collect::<Vec<_>>());
            break;
        };
        if depth + 1 == key.len() {
            let new = format!("{} {}", line.head, spelled(value));
            lines.splice(at..=at, iter::once(new));
            break;
        }
        from = at + 1;
        let inside = "  ".repeat(depth + 1);
        let is_below = |line: &&String| line.trim().is_empty() || line.starts_with(&inside);
        until = from + lines.iter().take(until).skip(from).take_while(is_below).count();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(path: &str) -> Key {
        path.split(" > ").map(str::to_owned).collect()
    }

    #[test]
    fn a_setting_goes_where_rpcs3_has_it_and_no_other_line_moves() {
        for (text, path, value, expected) in [
            ("Video:\n  A: 1", "Video > A", "2", "Video:\n  A: 2"),
            (
                "Video:\n  A: 1\n",
                "Core > PPU Decoder",
                "Interpreter (static)",
                "Video:\n  A: 1\nCore:\n  PPU Decoder: Interpreter (static)\n",
            ),
            (
                "Video:\n  Vulkan:\n    A: 1\n  B: 2\nAudio:\n  A: 3\n",
                "Video > Vulkan > B",
                "4",
                "Video:\n  Vulkan:\n    A: 1\n    B: 4\n  B: 2\nAudio:\n  A: 3\n",
            ),
            ("", "Input/Output > Mouse", "Null", "\"Input/Output\":\n  Mouse: \"Null\"\n"),
            ("# mine\n\"A\":\n  'B': x # why\n", "A > B", "y", "# mine\n\"A\":\n  'B': y\n"),
        ] {
            let written = with(text, &key(path), value);
            assert_eq!(written.trim_end(), expected.trim_end());
            assert_eq!(values(&written).unwrap()[&key(path)], value);
        }
    }

    #[test]
    fn what_rpcs3_did_not_write_is_not_guessed() {
        for text in [
            "Video: {Frame limit: 30}\n",
            "A: 1\n  B: 2\n",
            "A:\n    B: 2\n",
            " A: 1\n",
            "A: |\n  x\n",
            "A: *b\n",
            "words\n",
        ] {
            assert_eq!(values(text), None, "{text:?}");
        }
        let text = "Core:\n  Libraries Control:\n    - a.sprx:lle\n  X: \"\"\nLog: {}\nVFS:\n";
        assert_eq!(values(text).unwrap(), BTreeMap::from([(key("Core > X"), String::new())]));
    }

    #[test]
    fn the_first_settings_are_of_that_form() {
        for file in ["linux/config.yml", "windows/config/config.yml"] {
            let path = crate::packs::testing::catalog().join("rpcs3/seed").join(file);
            let found = values(&std::fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(found[&key("Video > Vulkan > Adapter")], "", "{file}: no graphics card of another PC");
            assert!(found.len() > 200, "{file}: {}", found.len());
        }
    }
}
