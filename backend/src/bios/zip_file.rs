//! A dropped zip, opened with limits. Nobody vouched for it.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use platform::files;
use zip::{ZipArchive, result::ZipError};

use super::intake::Limits;

/// The record that ends a zip, and the longest comment after it.
const END: &[u8] = b"PK\x05\x06";
const END_ROOM: u64 = 22 + 65_535;

/// Why a dropped file could not be opened.
#[derive(Debug)]
pub enum Fault {
    /// In words for the player. The file itself is the reason.
    Refused(String),
    /// A full disk, a file another program holds: tried again later.
    Later(String),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        // Without a code it comes from the archive: a wrong checksum, an end that is missing.
        match error.raw_os_error() {
            Some(_) => Self::Later(error.to_string()),
            None => Self::damaged(),
        }
    }
}

impl From<ZipError> for Fault {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) => error.into(),
            _ => Self::damaged(),
        }
    }
}

impl Fault {
    fn damaged() -> Self {
        Self::Refused("It could not be read. Copy it again.".into())
    }
}

/// How many bytes the list of members takes. `None`: no end of a zip, so this is none, or half of one.
pub fn members_size(path: &Path) -> io::Result<Option<u64>> {
    let mut file = File::open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(size.saturating_sub(END_ROOM)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    // The largest of them all: which one the reader takes is its own affair.
    let sizes = tail.windows(16).filter(|bytes| bytes.starts_with(END)).filter_map(|bytes| {
        let size = bytes.get(12..16)?.try_into().ok()?;
        Some(u64::from(u32::from_le_bytes(size)))
    });
    Ok(sizes.max())
}

/// What one dropped archive may still take, and where its members land: numbered files, never their path.
pub struct Opened<'a> {
    limits: &'a Limits,
    folder: PathBuf,
    bytes: u64,
    files: usize,
    /// Members too big to be anything GameCore knows, left where they are.
    pub skipped: usize,
}

impl<'a> Opened<'a> {
    pub fn new(folder: PathBuf, limits: &'a Limits) -> Self {
        Self { limits, folder, bytes: limits.unpacked, files: 0, skipped: 0 }
    }

    pub fn is_used(&self) -> bool {
        self.files > 0 || self.skipped > 0
    }

    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.folder);
    }

    /// Every member, as `<name>/<its path>` and the file that holds it.
    pub fn unpack(&mut self, name: &str, path: &Path) -> Result<Vec<(String, PathBuf)>, Fault> {
        fs::create_dir_all(&self.folder)?;
        // Looked at before the list is read: all of it goes to memory.
        if members_size(path)?.is_some_and(|size| size > self.limits.members_size) {
            return Err(self.too_many());
        }
        let mut zip = ZipArchive::new(File::open(path)?)?;
        let mut members = Vec::new();
        for index in 0..zip.len() {
            let entry = zip.by_index_raw(index)?;
            let member = entry.name()?.replace('\\', "/");
            let is_outside = member.starts_with('/') || member.split('/').any(|part| part == "..");
            if entry.is_dir() || member.ends_with('/') || is_outside {
                continue;
            }
            if entry.encrypted() {
                let sentence = "It has a password. Make a zip without one, or drop the files themselves.";
                return Err(Fault::Refused(sentence.into()));
            }
            let size = entry.size();
            drop(entry);
            if size > self.limits.member {
                self.skipped += 1;
                continue;
            }
            self.files += 1;
            if self.files > self.limits.files {
                return Err(self.too_many());
            }
            if files::disk_space(&self.folder)?.free < size.saturating_add(self.limits.spare_room) {
                return Err(Fault::Later("not enough free space to open it".into()));
            }
            // One byte more than what is left: a header can lie about the size.
            let most = self.bytes.min(self.limits.member);
            let mut content = Vec::with_capacity(usize::try_from(size).unwrap_or_default());
            zip.by_index(index)?.take(most.saturating_add(1)).read_to_end(&mut content)?;
            let written = content.len() as u64;
            let Some(left) = self.bytes.checked_sub(written) else {
                let limit = self.limits.unpacked >> 30;
                return Err(Fault::Refused(format!("It expands to more than {limit} GB.")));
            };
            self.bytes = left;
            if written > self.limits.member {
                return Err(Fault::damaged());
            }
            let file = self.folder.join(self.files.to_string());
            files::write_atomically(&file, &content)?;
            members.push((format!("{name}/{member}"), file));
        }
        Ok(members)
    }

    fn too_many(&self) -> Fault {
        Fault::Refused(format!("It holds more than {} files.", self.limits.files))
    }
}
