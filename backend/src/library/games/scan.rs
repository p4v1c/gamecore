//! What a ROM folder shows: its direct children, one entry for a game of several files.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::discs;
use crate::foundation::text;

/// What a tile says of its folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// `*.nes`, case ignored. Empty: every file.
    pub extensions: Vec<String>,
    /// A game is a folder.
    pub scan_dirs: bool,
    pub ports_only: bool,
}

/// One child of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
}

impl Entry {
    pub fn lower_name(&self) -> String {
        self.name.to_lowercase()
    }

    pub fn lower_suffix(&self) -> String {
        text::suffix(&self.name).to_lowercase()
    }
}

/// What a file that may be a native port turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortAnswer {
    /// Shown in every system, whatever its extensions.
    Port,
    /// The emulator's own.
    NoPort,
    /// Nobody allowed it.
    Refused,
}

pub struct Shown {
    pub entry: Entry,
    /// Of the file, links followed. Says nothing for a folder.
    pub size: u64,
    pub is_folder: bool,
    pub is_port: bool,
}

pub struct Scan {
    pub shown: Vec<Shown>,
    /// The small files whose content decided what is hidden.
    pub descriptors: Vec<PathBuf>,
    /// The files that were asked about, with the answer.
    pub ports: Vec<(PathBuf, PortAnswer)>,
}

/// By name in lower case, as every list shows them.
pub fn children(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for child in fs::read_dir(folder)? {
        let child = child?;
        match child.file_name().into_string() {
            Ok(name) => entries.push(Entry { name, path: child.path() }),
            // It could not travel to the interface and back.
            Err(name) => log::debug!("{}: not a text, left out", Path::new(&name).display()),
        }
    }
    entries.sort_by_cached_key(Entry::lower_name);
    Ok(entries)
}

/// `ask_port`: `None` for a file that cannot be one.
pub fn scan(
    folder: &Path,
    rules: &Rules,
    ask_port: impl Fn(&Path) -> Option<PortAnswer>,
) -> io::Result<Scan> {
    let entries = children(folder)?;
    let discs =
        if rules.scan_dirs { discs::Hidden::default() } else { discs::hidden(&entries, &rules.extensions) };
    let mut scan = Scan { shown: Vec::new(), descriptors: discs.read, ports: Vec::new() };
    for entry in entries {
        let lower_name = entry.lower_name();
        if lower_name.starts_with('.') || lower_name.contains("example") {
            continue;
        }
        // A link that leads nowhere, or a file that has just gone: the others are still shown.
        let Ok(found) = fs::metadata(&entry.path) else { continue };
        let port = if found.is_file() { ask_port(&entry.path) } else { None };
        scan.ports.extend(port.map(|port| (entry.path.clone(), port)));
        let is_port = port == Some(PortAnswer::Port);
        let is_shown = match port {
            Some(PortAnswer::Port) => true,
            Some(PortAnswer::Refused) => false,
            _ if rules.ports_only => false,
            _ if rules.scan_dirs => found.is_dir(),
            _ => {
                found.is_file()
                    && matches_any(&lower_name, &rules.extensions)
                    && !discs.by_name.contains_key(&lower_name)
            }
        };
        if is_shown {
            scan.shown.push(Shown { entry, size: found.len(), is_folder: found.is_dir(), is_port });
        }
    }
    Ok(scan)
}

/// Whether one of the patterns takes this name, given in lower case. No pattern takes every name.
pub fn matches_any(lower_name: &str, patterns: &[String]) -> bool {
    patterns.is_empty() || patterns.iter().any(|pattern| matches(&pattern.to_lowercase(), lower_name))
}

/// A shell pattern: `*`, `?`, `[ab]`, `[a-f]`, `[!a]`.
fn matches(pattern: &str, name: &str) -> bool {
    if let Some(end) = pattern.strip_prefix('*')
        && !end.contains(['*', '?', '['])
    {
        return name.ends_with(end);
    }
    let (mut pattern, mut name) = (pattern, name);
    // Where to go on when what follows the last `*` does not fit: that star takes one letter more.
    let mut again: Option<(&str, &str)> = None;
    loop {
        if let Some(rest) = pattern.strip_prefix('*') {
            again = Some((rest, name));
            pattern = rest;
            continue;
        }
        let mut letters = name.chars();
        match letters.next() {
            None if pattern.is_empty() => return true,
            None => return false,
            Some(letter) => {
                if let Some(rest) = after_letter(pattern, letter) {
                    (pattern, name) = (rest, letters.as_str());
                    continue;
                }
            }
        }
        let Some((rest, from)) = again else { return false };
        let mut letters = from.chars();
        letters.next();
        again = Some((rest, letters.as_str()));
        (pattern, name) = (rest, letters.as_str());
    }
}

/// The pattern after the part that takes this one letter.
fn after_letter(pattern: &str, letter: char) -> Option<&str> {
    let mut rest = pattern.chars();
    let first = rest.next()?;
    if first == '['
        && let Some((set, after)) = split_set(rest.as_str())
    {
        let (set, is_wanted) = set.strip_prefix('!').map_or((set, true), |set| (set, false));
        return (is_in_set(set, letter) == is_wanted).then_some(after);
    }
    (first == '?' || first == letter).then_some(rest.as_str())
}

/// `ab]rest`: the set and the rest. A `]` in front belongs to the set.
fn split_set(text: &str) -> Option<(&str, &str)> {
    let mark = usize::from(text.starts_with('!'));
    let from = mark + usize::from(text.get(mark..)?.starts_with(']'));
    let end = from + text.get(from..)?.find(']')?;
    Some((text.get(..end)?, text.get(end + 1..)?))
}

fn is_in_set(set: &str, letter: char) -> bool {
    let letters: Vec<char> = set.chars().collect();
    let mut left = letters.as_slice();
    loop {
        left = match left {
            [] => return false,
            [from, '-', to, ..] if (*from..=*to).contains(&letter) => return true,
            [_, '-', _, rest @ ..] => rest,
            [one, ..] if *one == letter => return true,
            [_, rest @ ..] => rest,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(folder: &Path, rules: &Rules) -> Vec<String> {
        let scan = scan(folder, rules, |path| {
            (path.extension()? == "sh").then(|| match fs::read_to_string(path) {
                Ok(text) if text == "allowed" => PortAnswer::Port,
                _ => PortAnswer::Refused,
            })
        });
        scan.unwrap().shown.into_iter().map(|shown| shown.entry.name).collect()
    }

    fn folder_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (name, content) in files {
            fs::write(folder.path().join(name), content).unwrap();
        }
        folder
    }

    fn only(extensions: &[&str]) -> Rules {
        Rules { extensions: extensions.iter().map(|text| (*text).to_owned()).collect(), ..Rules::default() }
    }

    // spec 02 R8
    #[test]
    fn patterns_are_those_of_a_shell_and_ignore_case() {
        for (pattern, name, wanted) in [
            ("*.iso", "Melee.ISO", true),
            ("*.ISO", "melee.iso", true),
            ("*.iso", "melee.iso.txt", false),
            ("disc?.b[ia]n", "Disc1.bin", true),
            ("disc[0-3].*", "disc4.bin", false),
            ("disc[!0-3].*", "disc4.bin", true),
            ("*a*b", "xaxbxb", true),
            ("*a*b", "xaxbxc", false),
            ("a[", "a[", true),
            ("[]]", "]", true),
            ("[!]]", "]", false),
            ("*", "", true),
        ] {
            assert_eq!(matches_any(&name.to_lowercase(), &[pattern.to_owned()]), wanted, "{pattern} {name}");
        }
    }

    #[test]
    fn placeholders_and_hidden_files_are_not_games() {
        let folder = folder_with(&[
            (".hidden.nes", ""),
            ("Example.nes", ""),
            ("b.nes", ""),
            ("A.nes", ""),
            ("a.txt", ""),
        ]);
        fs::create_dir(folder.path().join("folder.nes")).unwrap();
        assert_eq!(names(folder.path(), &only(&["*.nes"])), ["A.nes", "b.nes"]);
        let folders = Rules { scan_dirs: true, ..Rules::default() };
        assert_eq!(names(folder.path(), &folders), ["folder.nes"]);
    }

    #[test]
    fn a_port_is_shown_everywhere_and_a_refused_one_nowhere() {
        let folder = folder_with(&[("a.nes", ""), ("Port.sh", "allowed"), ("sent.sh", "")]);
        assert_eq!(names(folder.path(), &only(&["*.nes"])), ["a.nes", "Port.sh"]);
        assert_eq!(names(folder.path(), &only(&[])), ["a.nes", "Port.sh"]);
        for rules in
            [Rules { scan_dirs: true, ..Rules::default() }, Rules { ports_only: true, ..Rules::default() }]
        {
            assert_eq!(names(folder.path(), &rules), ["Port.sh"]);
        }
    }

    // spec 02 R9, R13
    #[test]
    fn a_link_that_leads_nowhere_is_left_out() {
        let folder = folder_with(&[("a.nes", "")]);
        let gone = tempfile::tempdir().unwrap();
        platform::files::link_dir(&folder.path().join("b.nes"), gone.path()).unwrap();
        gone.close().unwrap();
        assert_eq!(names(folder.path(), &only(&[])), ["a.nes"]);
        assert!(scan(&folder.path().join("unplugged"), &only(&[]), |_| None).is_err());
    }
}
