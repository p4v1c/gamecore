//! Reads what an emulator adds to its log after the start. Spec 05 §1.5.

use std::{
    collections::HashMap,
    fs::{self, File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use regex::Regex;

/// Read at each look. RPCS3 writes 200 KB a second while it prepares a game.
const MOST_READ: u64 = 4 << 20;
/// A line longer than this is a dump, not a word about the start.
const LONGEST_LINE: usize = 64 << 10;
/// What is compared to know a file that grew from one that was made again.
const SAMPLE: u64 = 1024;

/// A file as it was before the start.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    size: u64,
    created: Option<SystemTime>,
    /// Its last bytes. Windows gives a file made again the date of the old one.
    end: Vec<u8>,
}

impl Mark {
    fn of(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let about = file.metadata()?;
        let end = read_at(&mut file, about.len().saturating_sub(SAMPLE), SAMPLE)?;
        Ok(Self { size: about.len(), created: about.created().ok(), end })
    }

    /// Whether `file` is this one, with more in it.
    fn is_start_of(&self, file: &mut File, about: &Metadata) -> io::Result<bool> {
        let from = self.size.saturating_sub(SAMPLE);
        Ok(about.len() >= self.size
            && about.created().ok() == self.created
            && read_at(file, from, self.size - from)? == self.end)
    }
}

fn read_at(file: &mut File, from: u64, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(from))?;
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub struct LogCursor {
    /// `*` stands for any part of a name. A `[` is a letter: `Uncharted [PC]`.
    pattern: PathBuf,
    wanted: Regex,
    before: HashMap<PathBuf, Mark>,
    path: PathBuf,
    created: Option<SystemTime>,
    offset: u64,
    unfinished: Vec<u8>,
}

impl LogCursor {
    /// Made before the start: what the last game wrote does not count. Blocks.
    pub fn new(pattern: PathBuf, wanted: Regex) -> Self {
        let marks =
            matching(&pattern).into_iter().filter_map(|path| Some((path.clone(), Mark::of(&path).ok()?)));
        Self {
            before: marks.collect(),
            pattern,
            wanted,
            path: PathBuf::new(),
            created: None,
            offset: 0,
            unfinished: Vec::new(),
        }
    }

    /// Whether a line written since the last look fits. A file that cannot be read now may be read at the
    /// next look. Blocks.
    pub fn has_line(&mut self) -> bool {
        self.look().unwrap_or(false)
    }

    fn look(&mut self) -> io::Result<bool> {
        let dated = matching(&self.pattern)
            .into_iter()
            .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)));
        let Some((_, newest)) = dated.max() else { return Ok(false) };
        let mut file = File::open(&newest)?;
        let about = file.metadata()?;
        let created = about.created().ok();
        if newest != self.path || created != self.created {
            let grew = match self.before.get(&newest) {
                Some(mark) => mark.is_start_of(&mut file, &about)?.then_some(mark.size),
                None => None,
            };
            self.offset = grew.unwrap_or(0);
            self.unfinished.clear();
            (self.path, self.created) = (newest, created);
        }
        if about.len() < self.offset {
            self.offset = 0;
            self.unfinished.clear();
        }
        let bytes = read_at(&mut file, self.offset, MOST_READ)?;
        self.offset += bytes.len() as u64;
        self.unfinished.extend(bytes);
        let Some(end) = self.unfinished.iter().rposition(|byte| *byte == b'\n') else {
            self.forget_long_line();
            return Ok(false);
        };
        let rest = self.unfinished.split_off(end + 1);
        let lines = std::mem::replace(&mut self.unfinished, rest);
        self.forget_long_line();
        Ok(lines.split(|byte| *byte == b'\n').any(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            !line.is_empty() && self.wanted.is_match(&String::from_utf8_lossy(line))
        }))
    }

    fn forget_long_line(&mut self) {
        let extra = self.unfinished.len().saturating_sub(LONGEST_LINE);
        self.unfinished.drain(..extra);
    }
}

fn matching(pattern: &Path) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::new()];
    for part in pattern.components() {
        let name = part.as_os_str().to_string_lossy();
        if !matches!(part, Component::Normal(_)) || !name.contains('*') {
            found.iter_mut().for_each(|path| path.push(part));
            continue;
        }
        let Ok(fits) = Regex::new(&format!("^{}$", regex::escape(&name).replace(r"\*", ".*"))) else {
            return Vec::new();
        };
        let entries = found.iter().flat_map(|folder| fs::read_dir(folder).into_iter().flatten().flatten());
        found = entries
            .filter(|entry| fits.is_match(&entry.file_name().to_string_lossy()))
            .map(|entry| entry.path())
            .collect();
    }
    found.retain(|path| path.is_file());
    found
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;

    use super::*;

    fn cursor(folder: &TempDir, pattern: &str) -> LogCursor {
        LogCursor::new(folder.path().join(pattern), Regex::new("^Game running").unwrap())
    }

    fn append(path: &Path, text: &str) {
        let mut file = File::options().create(true).append(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    // spec 05 R45
    #[test]
    fn a_line_of_the_last_game_does_not_count() {
        let folder = TempDir::new().unwrap();
        let log = folder.path().join("a.log");
        append(&log, "start\nGame running\n");
        let mut cursor = cursor(&folder, "a.log");
        assert!(!cursor.has_line());
        append(&log, "start\n");
        assert!(!cursor.has_line());
        append(&log, "Game running\n");
        assert!(cursor.has_line());
    }

    // spec 05 R45
    #[test]
    fn a_log_made_again_or_emptied_is_read_from_its_start() {
        let folder = TempDir::new().unwrap();
        let log = folder.path().join("a.log");
        append(&log, "an old line that is quite long\n");
        let mut made_again = cursor(&folder, "a.log");
        fs::remove_file(&log).unwrap();
        append(&log, "Game running\nand more text than the old file had in it\n");
        assert!(made_again.has_line());

        let mut emptied = cursor(&folder, "a.log");
        File::create(&log).unwrap();
        append(&log, "Game running\n");
        assert!(emptied.has_line());
        File::create(&log).unwrap();
        assert!(!emptied.has_line());
        append(&log, "Game running\n");
        assert!(emptied.has_line());
    }

    // spec 05 R45
    #[test]
    fn a_new_file_for_each_game_is_followed_and_a_missing_one_waited_for() {
        let folder = TempDir::new().unwrap();
        let mut cursor = cursor(&folder, "Emu [PC]/logs/*.log");
        assert!(!cursor.has_line());
        let logs = folder.path().join("Emu [PC]/logs");
        fs::create_dir_all(&logs).unwrap();
        append(&logs.join("2.log"), "Game running\n");
        append(&logs.join("2.txt"), "nothing\n");
        assert!(cursor.has_line());
    }

    // spec 05 R45
    #[test]
    fn a_line_written_in_two_halves_is_one_line() {
        let folder = TempDir::new().unwrap();
        let log = folder.path().join("a.log");
        let mut cursor = cursor(&folder, "a.log");
        append(&log, "Game run");
        assert!(!cursor.has_line());
        append(&log, "ning\r\n");
        assert!(cursor.has_line());
        // An endless line is not kept whole, nor are bytes that are not text a fault.
        append(&log, &"x".repeat(LONGEST_LINE * 2));
        assert!(!cursor.has_line());
        assert_eq!(cursor.unfinished.len(), LONGEST_LINE);
    }

    // spec 05 R46
    #[test]
    fn the_emulator_may_delete_its_log_while_it_is_followed() {
        let folder = TempDir::new().unwrap();
        let log = folder.path().join("a.log");
        append(&log, "one\n");
        let mut cursor = cursor(&folder, "a.log");
        let held = File::open(&log).unwrap();
        fs::remove_file(&log).unwrap();
        assert!(!cursor.has_line());
        drop(held);
    }
}
