//! Plain functions on files, the same names on both systems. Harmless in a temporary folder.
//!
//! What differs is in `linux/files.rs` and `windows/files.rs`.

use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use crate::crash_point;
#[cfg(target_os = "linux")]
use crate::linux::files as system;
#[cfg(windows)]
use crate::windows::files as system;

const UNFINISHED: &str = ".gamecore-tmp";
/// No write lasts this long: an older temporary file belongs to nobody.
const FORGOTTEN: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    /// What this account may still write.
    pub free: u64,
}

/// Puts `bytes` at `path`, whole or not at all, also over a power cut. The only way to write player data.
///
/// The folder must exist: creating it would write on the system disk when the player's own is unplugged.
/// The rights of a file already there are kept.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_beside(path, &mut &*bytes, None).map(drop)
}

/// The same for what is too large to hold in memory. Gives its size. An error of `from` leaves no file.
pub fn copy_atomically(from: &mut dyn Read, path: &Path) -> io::Result<u64> {
    write_beside(path, from, None)
}

/// Fills a file of a folder nobody reads yet, without waiting for the disk, which takes minutes for thousands
/// of small ones. Call `flush` before anything relies on them.
pub fn write_unflushed(path: &Path, from: &mut dyn Read) -> io::Result<u64> {
    io::copy(from, &mut File::create(path)?)
}

/// Waits until these files are on the disk itself, and their folders.
pub fn flush(files: &[PathBuf]) -> io::Result<()> {
    for file in files {
        // Windows only flushes what was opened to be written.
        OpenOptions::new().write(true).open(file)?.sync_all()?;
    }
    let folders: BTreeSet<_> = files.iter().filter_map(|file| file.parent()).collect();
    folders.into_iter().try_for_each(system::flush_folder)
}

/// The same for a secret: only this account can read the file.
pub fn write_private_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomically_as(path, bytes, &|_| Ok(()))
}

/// The same, and `finish` gives the file its last rights before it has its name: rights given after the rename
/// are lost by a power cut in the next seconds, and a program nobody may start is what is left.
pub fn write_atomically_as(
    path: &Path,
    bytes: &[u8],
    finish: &dyn Fn(&File) -> io::Result<()>,
) -> io::Result<()> {
    write_beside(path, &mut &*bytes, Some(finish)).map(drop)
}

/// What is still done to the new file before it takes its place.
type Finish<'a> = dyn Fn(&File) -> io::Result<()> + 'a;

/// `finish`: private from its first byte, then this. `None`: the rights of the file already there.
fn write_beside(path: &Path, from: &mut dyn Read, finish: Option<&Finish<'_>>) -> io::Result<u64> {
    // Not named after the target, whose name may already be as long as the disk allows.
    static LAST: AtomicU64 = AtomicU64::new(0);
    let number = LAST.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".{}-{number}{UNFINISHED}", process::id()));

    let written = (|| -> io::Result<u64> {
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(&temporary)?;
        if finish.is_some() {
            make_private(&file)?;
        } else if let Ok(present) = fs::metadata(path) {
            file.set_permissions(present.permissions())?;
        }
        crash_point("write:created");
        let size = io::copy(from, &mut file)?;
        crash_point("write:written");
        if let Some(finish) = finish {
            finish(&file)?;
        }
        // The rename alone survives a power cut on NTFS and ext4, and leaves zeros or nothing in the file.
        file.sync_all()?;
        drop(file);
        crash_point("write:flushed");
        replace_file(&temporary, path)?;
        Ok(size)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    let size = written?;
    crash_point("write:renamed");
    system::flush_folder(path.parent().unwrap_or(Path::new(".")))?;
    Ok(size)
}

/// Opens a file that is there to be locked, and leaves what is in it.
///
/// Windows locks a file only for who may read or write it, and refuses who may only append.
pub fn open_lock(path: &Path) -> io::Result<File> {
    File::options().read(true).append(true).create(true).open(path)
}

/// Copies a file of any size to `to`, with its date and rights. Under another name until it is whole: a
/// copy cut short is never taken for the file. Nothing is written over.
pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (long_path(from), long_path(to));
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file of that name is already there"));
    }
    let mut unfinished = to.clone().into_os_string();
    unfinished.push(".importing");
    let copied = (|| {
        let mut source = File::open(&from)?;
        let about = source.metadata()?;
        // One left by a run that was cut may be read-only.
        let _ = fs::remove_file(&unfinished);
        let mut copy = File::create_new(&unfinished)?;
        let size = io::copy(&mut source, &mut copy)?;
        if size != about.len() {
            return Err(io::Error::other("it changed while it was read"));
        }
        copy.set_modified(about.modified()?)?;
        copy.set_permissions(about.permissions())?;
        copy.sync_all()?;
        drop(copy);
        replace_file(Path::new(&unfinished), &to)
    })();
    if copied.is_err() {
        let _ = fs::remove_file(&unfinished);
    }
    copied
}

/// Deletes what a power cut left of `write_atomically` in this folder, not in those inside it.
pub fn remove_leftovers(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let is_unfinished = entry.file_name().to_string_lossy().ends_with(UNFINISHED);
        let is_old = || {
            let age = entry.metadata().and_then(|found| found.modified()).map(|date| date.elapsed());
            matches!(age, Ok(Ok(age)) if age > FORGOTTEN)
        };
        if is_unfinished && is_old() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Renames `from` over `to`. Windows tries again for two seconds: an antivirus opens every new file.
pub fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    system::replace_file(from, to)
}

/// Reads a file another program may hold for an instant (Windows tries again).
pub fn read_shared(path: &Path) -> io::Result<Vec<u8>> {
    system::read_shared(path)
}

/// Only this account can read the file. On Windows the rights of its folder already say so.
pub fn make_private(file: &File) -> io::Result<()> {
    system::make_private(file)
}

/// Deletes a file, or empties it when another program holds it open.
pub fn remove_or_empty(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) if system::is_held(&error) => OpenOptions::new().write(true).open(path)?.set_len(0),
        answer => answer,
    }
}

/// Makes `link` lead to the folder `target`: a symlink, or a junction on Windows, which needs no right.
/// Refused when `link` exists or `target` is not a folder.
pub fn link_dir(link: &Path, target: &Path) -> io::Result<()> {
    if link.symlink_metadata().is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is taken", link.display())));
    }
    let target = std::path::absolute(target)?;
    if !target.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not a folder", target.display())));
    }
    system::link_dir(link, &target)
}

/// True for a link that leads nowhere too, and for a junction.
pub fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink())
}

pub fn link_target(link: &Path) -> io::Result<PathBuf> {
    let target = fs::read_link(link)?;
    // What Windows puts in front of a junction's target.
    let plain = target.to_str().and_then(|text| text.strip_prefix(r"\\?\")).map(PathBuf::from);
    Ok(plain.unwrap_or(target))
}

/// Removes the link itself, never what it leads to. Refused for a real folder.
pub fn unlink_dir(link: &Path) -> io::Result<()> {
    if !is_link(link) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a link", link.display())));
    }
    system::unlink_dir(link)
}

/// Whether a rename from one to the other is possible. Both must exist.
pub fn is_same_disk(a: &Path, b: &Path) -> io::Result<bool> {
    system::is_same_disk(a, b)
}

/// Room on the disk that holds `path`.
pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    system::disk_space(path)
}

/// The spelling that has no limit of 260 characters on Windows; the path itself on Linux.
pub fn long_path(path: &Path) -> PathBuf {
    system::long_path(path)
}

/// A folder as an emulator's settings can hold it. Windows: forward slashes, and its 8.3 name when it is not
/// ASCII. The folder must exist for that.
pub fn path_for_emulator(folder: &Path) -> String {
    system::path_for_emulator(folder)
}

/// The text that stands for a path in the name of a port's folder. Those names are on the players' disks:
/// lower case with `\` on Windows, as written on Linux.
pub fn path_identity(path: &Path) -> String {
    system::path_identity(path)
}

/// Whether a name sent by a client would leave its folder. Asked on the text, before the disk is touched:
/// resolving `\\host\share` signs in to that machine.
pub fn names_another_place(name: &str) -> bool {
    system::names_another_place(name)
}

/// Lets a running game go first. For the calling thread only.
pub fn lower_priority() {
    system::lower_priority();
}

#[cfg(test)]
mod tests;
