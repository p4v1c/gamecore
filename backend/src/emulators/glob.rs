//! Python's `fnmatch`, which the patterns of the packs are written for: `*` also crosses folders.

use regex::Regex;

#[derive(Debug)]
pub struct Glob(Option<Regex>);

impl Glob {
    pub fn new(pattern: &str) -> Self {
        Self::build(pattern, "(?s)")
    }

    /// For the files of the player: matching one too many loses nothing. `user/` is all there is in it.
    pub fn any_case(pattern: &str) -> Self {
        let inside = if pattern.ends_with('/') { "*" } else { "" };
        Self::build(&format!("{pattern}{inside}"), "(?si)")
    }

    fn build(pattern: &str, flags: &str) -> Self {
        let mut rule = format!("{flags}^");
        let mut rest = pattern;
        while let Some(first) = rest.chars().next() {
            rest = rest.get(first.len_utf8()..).unwrap_or_default();
            match first {
                '*' => rule.push_str(".*"),
                '?' => rule.push('.'),
                '[' => match set(rest) {
                    Some((set, after)) => {
                        rule.push_str(&set);
                        rest = after;
                    }
                    None => rule.push_str(r"\["),
                },
                _ => rule.push_str(&regex::escape(first.encode_utf8(&mut [0; 4]))),
            }
        }
        rule.push('$');
        Self(Regex::new(&rule).ok())
    }

    /// A pattern that means nothing matches nothing.
    pub fn matches(&self, name: &str) -> bool {
        self.0.as_ref().is_some_and(|rule| rule.is_match(name))
    }
}

/// `abc]...` and what follows it. A `]` that comes first is one of the set.
fn set(text: &str) -> Option<(String, &str)> {
    let (is_not, text) = text.strip_prefix('!').map_or((false, text), |rest| (true, rest));
    let end = text.char_indices().skip(1).find(|(_, letter)| *letter == ']')?.0;
    let (letters, after) = text.split_at_checked(end)?;
    let letters: String = letters
        .chars()
        .map(
            |letter| {
                if letter == '-' { "-".to_owned() } else { regex::escape(letter.encode_utf8(&mut [0; 4])) }
            },
        )
        .collect();
    Some((format!("[{}{letters}]", if is_not { "^" } else { "" }), after.strip_prefix(']')?))
}

/// Whether the text names one thing only.
pub fn is_plain(pattern: &str) -> bool {
    !pattern.contains(['*', '?', '['])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers of Python 3.12.
    #[test]
    fn patterns_match_as_python_s_do() {
        for (pattern, name, expected) in [
            ("emu-*-win.zip", "emu-1.2-win.zip", true),
            ("emu-*-win.zip", "emu-1.2-win.zip.sig", false),
            ("emu-*-win.zip", "Emu-1.2-win.zip", false),
            ("user/*", "user/a/b.sav", true),
            ("a?c", "abc", true),
            ("a.c", "abc", false),
            ("v[0-9]*", "v2.0", true),
            ("v[!0-9]*", "v2.0", false),
            ("a[b", "a[b", true),
            ("x+(1)", "x+(1)", true),
        ] {
            assert_eq!(Glob::new(pattern).matches(name), expected, "{pattern} {name}");
        }
        assert!(Glob::any_case("User/").matches("user/a.sav"));
        assert!(!Glob::any_case("User/").matches("user"));
    }
}
