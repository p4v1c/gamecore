//! The files of `logs/`: what other programs write there, how much there is, and emptying it. Spec 01 §3.6.
//!
//! - `launch/<system>/<date>-<game>.log`: what each game printed, the ten newest;
//! - `packs/<system>/`: a pack's own log.
//!
//! Those programs append, so a file can be emptied under them. The server's own files: `logs.rs`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use platform::files;
use serde::Serialize;

use super::text;

pub const CAP_EVERY: Duration = Duration::from_secs(30);
const MOST_BYTES: u64 = 4 * 1024 * 1024;
const LAUNCHES_KEPT: usize = 10;
const CUT: &[u8] = b"[earlier output cut: over the size cap]\n";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub files: u64,
    pub bytes: u64,
}

/// A name that is safe as a folder or a file: `unknown` when nothing of it is left.
pub fn safe_name(name: &str) -> String {
    let mut safe = String::new();
    for letter in text::base_name(name).chars() {
        if letter.is_ascii_alphanumeric() || "._-".contains(letter) {
            safe.push(letter);
        } else if !safe.ends_with('_') {
            safe.push('_');
        }
    }
    let safe: String = safe.trim_matches(['.', '_']).chars().take(80).collect();
    if safe.is_empty() { "unknown".to_owned() } else { safe }
}

/// `AA:BB:CC:xx:xx:FF`: tells two devices apart without following one.
pub fn mask_mac(mac: &str) -> String {
    match mac.split(':').collect::<Vec<_>>().as_slice() {
        [a, b, c, _, _, last] => format!("{a}:{b}:{c}:xx:xx:{last}"),
        _ => "xx".to_owned(),
    }
}

/// Text from outside, on one line: a line break in it cannot forge a second one.
pub fn one_line(text: &str) -> String {
    text.replace('\r', "\\r").replace('\n', "\\n")
}

/// Where a pack's own log goes: `GAMECORE_LOG_DIR` of the game.
pub fn pack_folder(logs: &Path, system_id: &str) -> PathBuf {
    logs.join("packs").join(safe_name(system_id))
}

/// The file a game prints to, with its command on the first line. `None` when it cannot be opened: a log
/// never costs the launch.
pub fn open_launch(logs: &Path, system_id: &str, game: &str, command: &str) -> Option<File> {
    let folder = logs.join("launch").join(safe_name(system_id));
    let opened = (|| -> io::Result<File> {
        fs::create_dir_all(&folder)?;
        // Names begin with their date.
        for old in files_in(&folder).iter().rev().skip(LAUNCHES_KEPT - 1) {
            let _ = files::remove_or_empty(old);
        }
        let date = jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S");
        let path = folder.join(format!("{date}-{}.log", safe_name(game)));
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "$ {command}")?;
        Ok(file)
    })();
    opened.inspect_err(|error| log::warn!("no log for this launch of {system_id}: {error}")).ok()
}

/// Empties a launch or pack log that grew too large. Its writer goes on.
pub fn cap(logs: &Path) {
    for path in ["launch", "packs"].iter().flat_map(|name| files_under(&logs.join(name))) {
        if path.metadata().is_ok_and(|found| found.len() > MOST_BYTES) {
            let cut = empty(&path).and_then(|()| OpenOptions::new().append(true).open(&path)?.write_all(CUT));
            if let Err(error) = cut {
                log::warn!("{}: {error}", path.display());
            }
        }
    }
}

/// An emptied file does not count.
pub fn usage(logs: &Path) -> Usage {
    let sizes = files_under(logs).into_iter().filter_map(|path| Some(path.metadata().ok()?.len()));
    sizes
        .filter(|size| *size > 0)
        .fold(Usage::default(), |sum, size| Usage { files: sum.files + 1, bytes: sum.bytes + size })
}

/// Deletes every log. One a running game or a pack may still write is emptied instead.
///
/// The caller holds the server's own files closed meanwhile.
pub(super) fn delete_all(logs: &Path) {
    for path in files_under(logs) {
        let parts: Vec<_> = path.strip_prefix(logs).into_iter().flatten().collect();
        let is_newest = || files_in(path.parent().unwrap_or(logs)).last() == Some(&path);
        let may_be_written = match parts.first().and_then(|name| name.to_str()) {
            Some("packs") => true,
            Some("launch") => is_newest(),
            _ => false,
        };
        let done = if may_be_written { empty(&path) } else { files::remove_or_empty(&path) };
        if let Err(error) = done {
            log::warn!("{}: {error}", path.display());
        }
    }
}

fn empty(path: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).open(path)?.set_len(0)
}

/// Sorted by name. Links are not followed.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let is_file = |entry: &fs::DirEntry| entry.file_type().is_ok_and(|kind| kind.is_file());
    let mut found: Vec<_> = entries.filter(is_file).map(|entry| entry.path()).collect();
    found.sort();
    found
}

fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut found = files_in(folder);
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(files_under(&entry.path()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn names_are_made_safe() {
        for (name, safe) in [
            ("Zelda (Europe).nes", "Zelda_Europe_.nes"),
            ("../../etc/passwd", "passwd"),
            ("..", "unknown"),
            ("ゼルダ", "unknown"),
            (r"C:\games\a b", "a_b"),
        ] {
            assert_eq!(safe_name(name), safe, "{name}");
        }
        assert_eq!(safe_name(&"x".repeat(200)).len(), 80);
    }

    // spec 01 R51
    #[test]
    fn an_address_is_masked_and_a_line_break_shown() {
        assert_eq!(mask_mac("AA:BB:CC:DD:EE:FF"), "AA:BB:CC:xx:xx:FF");
        assert_eq!(mask_mac("not a mac"), "xx");
        assert_eq!(one_line("a\r\nb"), "a\\r\\nb");
    }

    // spec 01 R49
    #[test]
    fn only_the_ten_newest_launches_stay() {
        let logs = tempfile::tempdir().unwrap();
        let folder = logs.path().join("launch/nes");
        for day in 10..25 {
            write(&folder.join(format!("202001{day}-000000-old.log")), b"x");
        }
        open_launch(logs.path(), "nes", "Zelda.nes", "retroarch Zelda.nes").unwrap();
        let kept = files_in(&folder);
        assert_eq!(kept.len(), 10);
        assert!(kept[0].to_string_lossy().contains("20200116"));
        assert_eq!(fs::read(&kept[9]).unwrap(), b"$ retroarch Zelda.nes\n");
    }

    // spec 01 R49
    #[test]
    fn a_log_that_grows_too_large_is_emptied_while_its_writer_goes_on() {
        let logs = tempfile::tempdir().unwrap();
        let mut game = open_launch(logs.path(), "nes", "a", "a").unwrap();
        game.write_all(&vec![b'x'; MOST_BYTES as usize + 1]).unwrap();
        cap(logs.path());
        game.write_all(b"later\n").unwrap();
        let path = files_under(logs.path()).remove(0);
        assert_eq!(fs::read(path).unwrap(), [CUT, b"later\n"].concat());
    }

    // spec 01 R50
    #[test]
    fn a_log_that_cannot_be_opened_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let logs = folder.path().join("logs");
        fs::write(&logs, b"a file where the folder should be").unwrap();
        assert!(open_launch(&logs, "nes", "a", "a").is_none());
    }

    // spec 01 R48
    #[test]
    fn a_purge_empties_what_a_running_game_or_a_pack_writes() {
        let logs = tempfile::tempdir().unwrap();
        let at = |name: &str| logs.path().join(name);
        for name in ["launch/nes/1.log", "launch/nes/2.log", "packs/ps2/a.log", "update/u.log", "old.log"] {
            write(&at(name), b"line");
        }
        assert_eq!(usage(logs.path()), Usage { files: 5, bytes: 20 });
        delete_all(logs.path());
        assert_eq!(usage(logs.path()), Usage::default());
        assert!(at("launch/nes/2.log").exists() && at("packs/ps2/a.log").exists());
        assert!(!at("launch/nes/1.log").exists() && !at("update/u.log").exists());
    }
}
