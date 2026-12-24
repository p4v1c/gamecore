//! Unpacks a zip or a 7z that came from the internet: nothing in it may be written outside its folder.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use platform::files;
use sevenz_rust2::{ArchiveReader, Password};
use zip::ZipArchive;

use crate::foundation::{Error, errors::Result, text::size_text};

/// A PC misbehaves on a full disk.
const SPARE_ROOM: u64 = 200 << 20;
/// RetroArch, the largest, unpacks to less than 1 GB.
const MAX_UNPACKED: u64 = 8 << 30;
const MAX_ENTRIES: usize = 100_000;
/// Each file is held in memory. The largest program of an emulator has less than 200 MB.
// ponytail: `platform::files` has no writer that takes a stream; use it when it has one.
const MAX_FILE: u64 = 1 << 30;
/// For the dictionary of a 7z, in KiB. RetroArch's asks for 64 MiB.
const MAX_MEMORY: usize = 1 << 20;
const SEVENZ_MAGIC: &[u8] = b"7z\xbc\xaf\x27\x1c";
/// Of a file's `windows_attributes`: a junction, or in the upper half the mode a Unix program wrote.
const REPARSE_POINT: u32 = 0x400;
const UNIX_KIND: u32 = 0xF000;
const UNIX_LINK: u32 = 0xA000;
const MAY_RUN: u32 = 0o111;

#[derive(Debug)]
pub struct Unpacked {
    /// What holds the program: most archives wrap it in a single folder.
    pub folder: PathBuf,
    /// The files a Unix program marked as programs. An emulator starts helpers of its own.
    pub programs: Vec<PathBuf>,
}

/// Empties `into` and unpacks there. `exclude` names folders to leave out, at any depth.
pub fn unpack(archive: &Path, into: &Path, exclude: &[&str]) -> Result<Unpacked> {
    clear(into);
    fs::create_dir_all(into).map_err(|error| unpacked(&error))?;
    let mut start = Vec::new();
    File::open(archive)
        .and_then(|file| file.take(SEVENZ_MAGIC.len() as u64).read_to_end(&mut start))
        .map_err(|error| unpacked(&error))?;
    let programs = if start == SEVENZ_MAGIC {
        unpack_7z(archive, into, exclude)?
    } else {
        unpack_zip(archive, into, exclude)?
    };
    let mut top = fs::read_dir(into)?.collect::<io::Result<Vec<_>>>()?;
    let folder = match (top.pop(), top.is_empty()) {
        (Some(only), true) if only.file_type()?.is_dir() => only.path(),
        _ => into.to_owned(),
    };
    Ok(Unpacked { folder, programs })
}

/// Deletes a folder of ours, as far as it can be. A read-only file alone would stop it on Windows.
pub fn clear(folder: &Path) {
    if fs::remove_dir_all(folder).is_ok() {
        return;
    }
    for file in files_of(folder) {
        let _ = allow_writing(&file);
    }
    let _ = fs::remove_dir_all(folder);
}

/// Windows neither replaces nor deletes a read-only file.
#[allow(clippy::permissions_set_readonly_false)]
pub fn allow_writing(file: &Path) -> io::Result<()> {
    let mut rights = fs::symlink_metadata(file)?.permissions();
    if rights.readonly() {
        // On Linux it lets anybody write, but the file is about to be replaced or deleted.
        rights.set_readonly(false);
        fs::set_permissions(file, rights)?;
    }
    Ok(())
}

/// Every file under `folder`, links not followed.
pub fn files_of(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(_) => found.push(entry.path()),
                Err(_) => {}
            }
        }
    }
    found.sort();
    found
}

pub fn need_room(folder: &Path, size: u64) -> Result<()> {
    let free = files::disk_space(folder)?.free;
    let needed = size.saturating_add(SPARE_ROOM);
    if free >= needed {
        return Ok(());
    }
    Err(Error::conflict(format!(
        "not enough room on the drive of the data folder: {} needed, {} free",
        size_text(needed),
        size_text(free)
    )))
}

/// The path of an archive, with `/`. Refused when either system would write it anywhere else.
pub fn safe_path(name: &str) -> Result<String> {
    // Azahar's zip has backslashes.
    let path = name.replace('\\', "/");
    let path = path.trim_end_matches('/');
    if !path.is_empty() && path.split('/').all(is_safe_name) {
        return Ok(path.to_owned());
    }
    let shown: String = name.chars().take(120).collect();
    Err(Error::conflict(format!("the archive holds an unsafe path: {shown:?}")))
}

/// The rule of Windows for both systems: it is the stricter one.
fn is_safe_name(name: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let is_port = ["COM", "LPT"].iter().any(|port| {
        let number = stem.strip_prefix(port).unwrap_or_default();
        number.chars().count() == 1 && number.contains(|digit| "123456789¹²³".contains(digit))
    });
    let is_bad = |letter: char| letter < ' ' || "<>:\"|?*".contains(letter);
    // `.` and `..` end with a dot too.
    !name.is_empty()
        && !name.contains(is_bad)
        && !name.ends_with([' ', '.'])
        && !is_port
        && !DEVICES.contains(&stem.as_str())
}

/// One entry, checked before anything is written.
struct Entry {
    path: String,
    is_folder: bool,
    is_link: bool,
    size: u64,
}

/// What may be written, in the order of the archive. `None`: a folder, or one that is left out.
fn check(entries: Vec<Entry>, into: &Path, exclude: &[&str]) -> Result<Vec<Option<String>>> {
    if entries.len() > MAX_ENTRIES {
        return Err(Error::conflict("the archive holds too many files"));
    }
    if entries.iter().any(|entry| entry.is_link) {
        return Err(Error::conflict("the archive holds a link, which could lead anywhere"));
    }
    let size = entries.iter().fold(0_u64, |size, entry| size.saturating_add(entry.size));
    need_room(into, size)?;
    if size > MAX_UNPACKED || entries.iter().any(|entry| entry.size > MAX_FILE) {
        return Err(Error::conflict("the archive is larger than allowed"));
    }
    Ok(entries
        .into_iter()
        .map(|entry| {
            let is_out = entry.path.split('/').any(|part| exclude.contains(&part));
            (!entry.is_folder && !is_out).then_some(entry.path)
        })
        .collect())
}

fn unpack_zip(archive: &Path, into: &Path, exclude: &[&str]) -> Result<Vec<PathBuf>> {
    let mut zip = ZipArchive::new(File::open(archive)?).map_err(|error| unpacked(&error))?;
    let mut entries = Vec::new();
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index).map_err(|error| unpacked(&error))?;
        let name = file.name().map_err(|error| unpacked(&error))?;
        entries.push(Entry {
            path: safe_path(&name)?,
            is_folder: file.is_dir() || name.ends_with('\\'),
            is_link: file.is_symlink(),
            size: file.size(),
        });
    }
    let mut writer = Writer::new(into);
    for (index, path) in check(entries, into, exclude)?.into_iter().enumerate() {
        let Some(path) = path else { continue };
        let mut file = zip.by_index(index).map_err(|error| unpacked(&error))?;
        let size = file.size();
        // Its CRC is checked at its end.
        let may_run = file.unix_mode().is_some_and(|mode| mode & MAY_RUN != 0);
        writer.write(&path, &mut file, size, may_run).map_err(|error| unpacked(&error))?;
    }
    Ok(writer.programs)
}

fn unpack_7z(archive: &Path, into: &Path, exclude: &[&str]) -> Result<Vec<PathBuf>> {
    let mut reader =
        ArchiveReader::new_with_memory_limit(File::open(archive)?, Password::empty(), MAX_MEMORY)
            .map_err(|error| unpacked(&error))?;
    let mut entries = Vec::new();
    for file in &reader.archive().files {
        let attributes = if file.has_windows_attributes { file.windows_attributes } else { 0 };
        entries.push(Entry {
            path: safe_path(&file.name)?,
            is_folder: file.is_directory || file.is_anti_item,
            is_link: attributes & REPARSE_POINT != 0 || (attributes >> 16) & UNIX_KIND == UNIX_LINK,
            size: file.size,
        });
    }
    // The reader gives the entries in an order of its own, by the names they have in the archive.
    let wanted: HashSet<String> = check(entries, into, exclude)?.into_iter().flatten().collect();
    let mut writer = Writer::new(into);
    reader
        .for_each_entries(|file, bytes| {
            // Checked above: the same names.
            let path = file.name.replace('\\', "/");
            if wanted.contains(&path) && !file.is_directory {
                let mode = if file.has_windows_attributes { file.windows_attributes >> 16 } else { 0 };
                writer.write(&path, bytes, file.size, mode & MAY_RUN != 0)?;
            }
            Ok(true)
        })
        .map_err(|error| unpacked(&error))?;
    Ok(writer.programs)
}

struct Writer<'a> {
    into: &'a Path,
    made: HashSet<PathBuf>,
    programs: Vec<PathBuf>,
}

impl<'a> Writer<'a> {
    fn new(into: &'a Path) -> Self {
        Self { into, made: HashSet::new(), programs: Vec::new() }
    }

    /// On the disk itself when it returns: the renames of the commit rely on it. `size` is what the archive
    /// announced, and what room was looked for.
    fn write(&mut self, path: &str, file: &mut dyn Read, size: u64, may_run: bool) -> io::Result<()> {
        let path = self.into.join(path);
        if let Some(folder) = path.parent()
            && self.made.insert(folder.to_owned())
        {
            fs::create_dir_all(folder)?;
        }
        let mut bytes = Vec::new();
        file.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(io::Error::other("a file has not the size it announced"));
        }
        files::write_atomically(&path, &bytes)?;
        if may_run {
            self.programs.push(path);
        }
        Ok(())
    }
}

fn unpacked(error: &dyn std::fmt::Display) -> Error {
    Error::conflict(format!("the archive could not be unpacked: {error}"))
}

#[cfg(test)]
pub mod tests;
