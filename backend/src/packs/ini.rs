//! Sections and keys of an INI file, as text: every byte that is not named stays. One option of any settings
//! file, also a YAML one, is `profiles::settings_text`.
//!
//! These write `key = value`, as the emulators here do, and know a section by its `[header]` alone on a line.

use std::ops::Range;

/// The lines of a section, with its header. Up to the next line that starts with `[`.
fn span(text: &str, header: &str) -> Option<Range<usize>> {
    let title = format!("[{header}]");
    let mut start = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        match start {
            None if line.trim() == title => start = Some(at),
            Some(start) if line.trim_start().starts_with('[') => return Some(start..at),
            _ => {}
        }
        at += line.len();
    }
    start.map(|start| start..at)
}

/// The end of lines this file has.
fn end_of_line(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn body_start(section: &str) -> usize {
    section.find('\n').map_or(section.len(), |end| end + 1)
}

/// The section with its header, as it is written. `None`: there is none.
pub fn section<'t>(text: &'t str, header: &str) -> Option<&'t str> {
    text.get(span(text, header)?)
}

/// The section without its header.
pub fn body<'t>(text: &'t str, header: &str) -> Option<&'t str> {
    let section = section(text, header)?;
    section.get(body_start(section)..)
}

/// Puts this body under the header. A missing section goes at the end, after one empty line.
pub fn set_body(text: &str, header: &str, body: &str) -> String {
    let end = end_of_line(text);
    // Else the next header would share the last line of a body that was cut there.
    let last = if body.is_empty() || body.ends_with('\n') { "" } else { end };
    match span(text, header) {
        Some(span) => {
            let start = span.start + body_start(text.get(span.clone()).unwrap_or_default());
            let head = text.get(..start).unwrap_or_default();
            // A header that ends the file without an end of line.
            let missing = if head.ends_with('\n') { "" } else { end };
            let rest = text.get(span.end..).unwrap_or_default();
            [head, missing, body, if rest.is_empty() { "" } else { last }, rest].concat()
        }
        None if text.trim().is_empty() => format!("[{header}]{end}{body}"),
        None => format!("{}{end}{end}[{header}]{end}{body}", text.trim_end()),
    }
}

/// Without this section and its header.
pub fn without(text: &str, header: &str) -> String {
    let Some(span) = span(text, header) else { return text.to_owned() };
    [text.get(..span.start).unwrap_or_default(), text.get(span.end..).unwrap_or_default()].concat()
}

/// Every section of a text, in order: its header, and the whole of it. What comes before the first is left
/// out.
pub fn sections<'t>(text: &'t str) -> Vec<(&'t str, &'t str)> {
    let mut starts = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let title = line.trim().strip_prefix('[').and_then(|title| title.strip_suffix(']'));
        starts.extend(title.map(|title| (title, at)));
        at += line.len();
    }
    let ends = starts.iter().skip(1).map(|(_, start)| *start).chain([text.len()]);
    let whole = |((title, start), end): (&(&'t str, usize), usize)| {
        (*title, text.get(*start..end).unwrap_or_default())
    };
    starts.iter().zip(ends).map(whole).collect()
}

/// The value of `key = value`, spaces around it left out.
pub fn value<'t>(text: &'t str, header: &str, key: &str) -> Option<&'t str> {
    body(text, header)?.lines().find_map(|line| value_in(line, key))
}

fn value_in<'l>(line: &'l str, key: &str) -> Option<&'l str> {
    let (name, value) = line.split_once('=')?;
    (name.trim() == key).then_some(value.trim())
}

/// Sets some options of one section. A line that is there keeps its place, also when it is written otherwise
/// than `key = value`, and one with that value already keeps its bytes; the others go after the last line of
/// the section that is not empty. `None`: there is no such section, which says that the file is not the one
/// that was thought.
pub fn set_keys(text: &str, header: &str, keys: &[(&str, &str)]) -> Option<String> {
    let body = body(text, header)?;
    let end = end_of_line(text);
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_owned).collect();
    for (key, value) in keys {
        let found = lines.iter_mut().find_map(|line| {
            let present = value_in(line, key)?.to_owned();
            Some((line, present))
        });
        match found {
            Some((_, present)) if present == *value => {}
            Some((line, _)) => *line = format!("{key} = {value}{end}"),
            None => {
                let at = lines.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1);
                // The last line of a file may have no end.
                if let Some(last) = at.checked_sub(1).and_then(|last| lines.get_mut(last))
                    && !last.ends_with('\n')
                {
                    last.push_str(end);
                }
                lines.insert(at, format!("{key} = {value}{end}"));
            }
        }
    }
    let new = lines.concat();
    Some(if new == body { text.to_owned() } else { set_body(text, header, &new) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str =
        "; mine\n[Pad]\nMultitapPort1 = false\n\n[Pad1]\nType = X\nUp=SDL-0/+Y\n\n[Other]\n a =  b\n";

    #[test]
    fn a_section_is_found_whole_and_by_its_exact_name() {
        assert_eq!(section(TEXT, "Pad1"), Some("[Pad1]\nType = X\nUp=SDL-0/+Y\n\n"));
        assert_eq!(body(TEXT, "Other"), Some(" a =  b\n"));
        assert_eq!((section(TEXT, "Pad2"), body("[a]", "a")), (None, Some("")));
        assert_eq!(
            sections(TEXT).iter().map(|(title, whole)| (*title, whole.len())).collect::<Vec<_>>(),
            [("Pad", 29), ("Pad1", 29), ("Other", 16)]
        );
        assert_eq!(value(TEXT, "Pad1", "Up"), Some("SDL-0/+Y"));
        assert_eq!(value(TEXT, "Pad1", "MultitapPort1"), None);
    }

    #[test]
    fn a_body_is_put_in_its_place_or_at_the_end() {
        let new = set_body(TEXT, "Pad1", "x = a\\nb\n\n");
        assert_eq!(new, TEXT.replace("Type = X\nUp=SDL-0/+Y\n\n", "x = a\\nb\n\n"));
        assert_eq!(set_body("a = 1\n\n\n", "New", "b = 2\n"), "a = 1\n\n[New]\nb = 2\n");
        assert_eq!(set_body("", "New", "b = 2\n"), "[New]\nb = 2\n");
        assert_eq!(set_body("[New]", "New", "b = 2\n"), "[New]\nb = 2\n");
        assert_eq!(set_body("[a]\r\nx = 1\r\n", "b", "y = 2\r\n"), "[a]\r\nx = 1\r\n\r\n[b]\r\ny = 2\r\n");
        assert_eq!(set_body("[a]\nx = 1\n[b]\n", "a", "x = 2"), "[a]\nx = 2\n[b]\n", "a body that was cut");
        assert_eq!(without(TEXT, "Pad1"), TEXT.replace("[Pad1]\nType = X\nUp=SDL-0/+Y\n\n", ""));
        assert_eq!(without(TEXT, "None"), TEXT);
    }

    #[test]
    fn options_are_set_and_every_other_byte_stays() {
        let set = |header, keys: &[(&str, &str)]| set_keys(TEXT, header, keys);
        assert_eq!(set("Pad2", &[("a", "b")]), None);
        assert_eq!(set("Other", &[("a", "b")]).unwrap(), TEXT, "the same value keeps its spaces");
        let new = set("Pad1", &[("Up", "SDL-1/+Y"), ("Down", "x"), ("Left", "y")]).unwrap();
        assert_eq!(new, TEXT.replace("Up=SDL-0/+Y\n", "Up = SDL-1/+Y\nDown = x\nLeft = y\n"));
        assert_eq!(set_keys("[a]\r\nb = 1", "a", &[("c", "2")]).unwrap(), "[a]\r\nb = 1\r\nc = 2\r\n");
    }
}
