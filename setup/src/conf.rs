//! `install.conf`: `KEY=value` lines, quoted as `shlex.quote` writes them. Read, never run. Spec 11 §1.12, §3.1.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, bail};

pub type Values = BTreeMap<String, String>;

pub fn read(path: &Path) -> Result<Values> {
    let bytes = platform::files::read_shared(path).with_context(|| path.display().to_string())?;
    let text = String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8 text", path.display()))?;
    parse(text.trim_start_matches('\u{feff}'))
}

/// `'...'` and `"..."` side by side are one value, kept to the letter; without quotes it ends at ` #`.
///
/// # Errors
/// A quote left open: half a password would be stored without a word.
pub fn parse(text: &str) -> Result<Values> {
    let mut values = Values::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        let value = if value.starts_with(['\'', '"']) {
            match quoted(value) {
                Some(value) => value,
                None => bail!(
                    "{key}: its quotes do not match. Write '...' around the value, or \"...\" when it holds a '"
                ),
            }
        } else {
            without_comment(value).to_owned()
        };
        values.insert(key.to_owned(), value);
    }
    Ok(values)
}

fn quoted(mut rest: &str) -> Option<String> {
    let mut value = String::new();
    while let Some(quote) = rest.chars().next().filter(|first| ['\'', '"'].contains(first)) {
        let (part, after) = rest.get(1..)?.split_once(quote)?;
        value.push_str(part);
        rest = after;
    }
    let is_comment = rest.starts_with(char::is_whitespace) && rest.trim_start().starts_with('#');
    (rest.is_empty() || is_comment).then_some(value)
}

fn without_comment(value: &str) -> &str {
    let mut previous = ' ';
    for (at, letter) in value.char_indices() {
        if letter == '#' && previous.is_whitespace() {
            return value.get(..at).unwrap_or_default().trim_end();
        }
        previous = letter;
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(line: &str) -> String {
        parse(line).unwrap().remove("KEY").unwrap()
    }

    // spec 11 R9
    #[test]
    fn a_quoted_value_is_kept_to_the_letter() {
        assert_eq!(one("KEY='a # b \\ %'  # why"), "a # b \\ %");
        assert_eq!(one("KEY=\"it's\""), "it's");
        // What shlex.quote writes for it's.
        assert_eq!(one(r#"KEY='it'"'"'s'"#), "it's");
        assert_eq!(one("  KEY = plain#1  # a comment"), "plain#1");
        assert_eq!(one("KEY="), "");
        assert_eq!(one("KEY=# nothing"), "");
    }

    // spec 11 R9
    #[test]
    fn a_quote_left_open_stops_the_install() {
        for line in ["KEY='half", "KEY='a'b", "KEY=\"a' "] {
            let refusal = parse(line).unwrap_err().to_string();
            assert!(refusal.starts_with("KEY: its quotes do not match"), "{line}: {refusal}");
        }
    }

    #[test]
    fn comments_and_other_lines_are_passed_over() {
        let values = parse("# KEY=no\r\n\r\nnothing\r\nKEY=1\r\nKEY=2\r\n").unwrap();
        assert_eq!(values, Values::from([("KEY".to_owned(), "2".to_owned())]));
    }
}
