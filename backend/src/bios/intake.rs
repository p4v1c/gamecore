//! The folder, the folders in it and its zips, as a list of recognised files.

use std::{
    collections::VecDeque,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use super::{
    identify::{Hit, Table, is_junk},
    place::{Outcome, Row},
    zip_file::{Fault, Opened, members_size},
};

pub const README: &str = "README.txt";

/// Against a wrong folder, and a hostile archive.
#[derive(Debug, Clone)]
pub struct Limits {
    /// In the folder, and in one dropped archive. A Switch firmware has about 250.
    pub files: usize,
    /// Rows of files nobody knows: a wrong folder must not bury the rest on the TV.
    pub rows: usize,
    /// Of one dropped file. A DSi NAND has 240 MB, a PS3 update 200 MB.
    pub file: u64,
    /// What one dropped archive may unpack to, with those inside it.
    pub unpacked: u64,
    /// Of one member, which is held in memory. A DSi NAND, the largest file that is known, has 240 MB; a
    /// game in a zip has gigabytes.
    // ponytail: a zip in a zip above it is not opened; no limit is needed once `platform::files` has a
    // writer that takes a stream.
    pub member: u64,
    /// The list of members of a zip: all of it is read in memory.
    pub members_size: u64,
    /// Left on the disk, whatever an archive holds.
    pub spare_room: u64,
    /// A zip in a zip in a zip. Deeper is no BIOS pack.
    pub depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            files: 5000,
            rows: 100,
            file: 2 << 30,
            unpacked: 4 << 30,
            member: 256 << 20,
            members_size: 4 << 20,
            spare_room: 1 << 30,
            depth: 3,
        }
    }
}

/// A dropped file: its path in the folder with `/`, its size, its time in nanoseconds.
pub type Dropped = (String, u64, u64);

/// What was dropped, sorted. Links and hidden entries (the trash of a file manager, our own work) are left
/// out.
pub fn listing(folder: &Path, limits: &Limits) -> Vec<Dropped> {
    let mut found = Vec::new();
    list(folder, "", limits.files, &mut found);
    found
}

fn list(folder: &Path, prefix: &str, limit: usize, found: &mut Vec<Dropped>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    let mut folders = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}{name}");
        if name.starts_with('.') || path == README {
            continue;
        }
        // Of the entry itself: a link is neither a file nor a folder here, a junction of Windows included.
        let Ok(metadata) = entry.metadata() else { continue };
        if metadata.is_dir() && !platform::files::is_link(&entry.path()) {
            folders.push((entry.path(), format!("{path}/")));
        } else if metadata.is_file() {
            let time = metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            let time = time.and_then(|time| u64::try_from(time.as_nanos()).ok()).unwrap_or_default();
            found.push((path, metadata.len(), time));
        }
        if found.len() >= limit {
            return;
        }
    }
    for (folder, prefix) in folders {
        if found.len() < limit {
            list(&folder, &prefix, limit, found);
        }
    }
}

/// A recognised file.
#[derive(Debug, Clone)]
pub struct Found {
    /// What the player dropped: itself, or the zip it is in.
    pub file: String,
    /// Its path in there.
    pub name: String,
    /// Its bytes.
    pub path: PathBuf,
    pub hit: Hit,
}

/// The recognised files, and the rows for the rest. `work` receives what the archives hold.
pub fn recognise(
    folder: &Path,
    files: &[Dropped],
    work: &Path,
    table: &Table,
    limits: &Limits,
) -> (Vec<Found>, Vec<Row>) {
    let (mut found, mut rest) = (Vec::new(), Vec::new());
    for (number, (file, size, _)) in files.iter().enumerate() {
        let mut archive = Opened::new(work.join(format!("zip{number}")), limits);
        let read = if *size > limits.file {
            let limit = limits.file >> 30;
            Err(Fault::Refused(format!("Too big for a system file (more than {limit} GB).")))
        } else {
            recognise_one(file, folder.join(file), &mut archive, table, limits)
        };
        let reason = match read {
            Ok((items, missed)) => {
                let reason = match (items.is_empty(), missed) {
                    (false, 0) => None,
                    (false, 1) => Some("1 other file in it: not known to GameCore.".to_owned()),
                    (false, missed) => Some(format!("{missed} other files in it: not known to GameCore.")),
                    (true, _) if archive.is_used() || (missed == 0 && is_archive(&folder.join(file))) => {
                        Some("Nothing in it is a BIOS, firmware or key file GameCore knows.".to_owned())
                    }
                    (true, 0) => None,
                    (true, _) => Some("Not a BIOS, firmware or key file GameCore knows.".to_owned()),
                };
                found.extend(items);
                reason
            }
            Err(Fault::Refused(reason)) => {
                archive.clear();
                Some(reason)
            }
            Err(Fault::Later(why)) => {
                archive.clear();
                let reason = format!("It could not be opened: {why}. GameCore will try again.");
                rest.push(Row::new(file, Outcome::Failed, reason));
                None
            }
        };
        rest.extend(reason.map(|reason| Row::new(file, Outcome::Unknown, reason)));
    }
    if rest.len() > limits.rows {
        let more = rest.len() - limits.rows;
        rest.truncate(limits.rows);
        let reason = "Not BIOS, firmware or key files GameCore knows.";
        rest.push(Row::new(&format!("{more} more files"), Outcome::Unknown, reason));
    }
    if files.len() >= limits.files {
        let limit = limits.files;
        let reason = format!("It holds more than {limit} files. GameCore looked at the first {limit} only.");
        rest.push(Row::new("The bios folder", Outcome::Unknown, reason));
    }
    (found, rest)
}

/// What is recognised in one dropped file, and how many files in it are not.
fn recognise_one(
    file: &str,
    path: PathBuf,
    archive: &mut Opened<'_>,
    table: &Table,
    limits: &Limits,
) -> Result<(Vec<Found>, usize), Fault> {
    let (mut found, mut missed) = (Vec::new(), 0);
    let mut queue = VecDeque::from([(file.to_owned(), path, 0)]);
    while let Some((name, path, depth)) = queue.pop_front() {
        if let Some(hit) = table.identify(&name, &path)? {
            found.push(Found { file: file.to_owned(), name, path, hit });
        } else if is_archive(&path) {
            if depth >= limits.depth {
                return Err(Fault::Refused("Zips nested too deep.".into()));
            }
            queue.extend(
                archive.unpack(&name, &path)?.into_iter().map(|(name, path)| (name, path, depth + 1)),
            );
        } else if let Some(kind) = other_archive(&path).filter(|_| depth == 0) {
            return Err(Fault::Refused(format!(
                "{kind} archives cannot be opened here. Make it a zip, or drop the files themselves."
            )));
        } else if !is_junk(&name) {
            missed += 1;
        }
    }
    Ok((found, missed + archive.skipped))
}

fn starts_with(path: &Path, magic: &[u8]) -> bool {
    let mut head = Vec::new();
    File::open(path).and_then(|file| file.take(magic.len() as u64).read_to_end(&mut head)).is_ok()
        && head == magic
}

fn is_archive(path: &Path) -> bool {
    starts_with(path, b"PK") && members_size(path).is_ok_and(|size| size.is_some())
}

fn other_archive(path: &Path) -> Option<&'static str> {
    let kinds: [(&[u8], _); 2] = [(b"7z\xbc\xaf\x27\x1c", "7z"), (b"Rar!\x1a\x07", "rar")];
    kinds.into_iter().find(|(magic, _)| starts_with(path, magic)).map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests;
