//! Windows: what `crate::files` leaves to the system.

use std::{
    ffi::{OsString, c_void},
    fs::{self, File, OpenOptions},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, HANDLE},
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, GetDiskFreeSpaceExW, GetShortPathNameW,
            GetVolumePathNameW,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::FSCTL_SET_REPARSE_POINT,
            SystemServices::IO_REPARSE_TAG_MOUNT_POINT,
            Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL},
        },
    },
    core::PCWSTR,
};

use crate::files::DiskSpace;

/// How long an antivirus keeps a file it has just seen appear.
const RENAME_WAITS: [Duration; 3] =
    [Duration::from_millis(100), Duration::from_millis(400), Duration::from_millis(1500)];
/// A backup or a sync client opens a settings file alone for an instant.
const READ_WAITS: [Duration; 3] =
    [Duration::from_millis(20), Duration::from_millis(100), Duration::from_millis(400)];
/// Beyond this a path needs its `\\?\` form.
const LONGEST_PLAIN_PATH: usize = 247;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn path_from(buffer: &[u16]) -> PathBuf {
    let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
    OsString::from_wide(buffer.get(..length).unwrap_or_default()).into()
}

pub fn is_held(error: &io::Error) -> bool {
    let code = error.raw_os_error().unwrap_or_default().cast_unsigned();
    [ERROR_ACCESS_DENIED.0, ERROR_SHARING_VIOLATION.0, ERROR_LOCK_VIOLATION.0].contains(&code)
}

fn try_again<T>(waits: &[Duration], action: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for wait in waits {
        match action() {
            Err(error) if is_held(&error) => thread::sleep(*wait),
            answer => return answer,
        }
    }
    action()
}

pub fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    try_again(&RENAME_WAITS, || fs::rename(from, to))
}

/// NTFS writes the rename in its journal by itself.
pub fn flush_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}

pub fn read_shared(path: &Path) -> io::Result<Vec<u8>> {
    try_again(&READ_WAITS, || fs::read(path))
}

pub fn make_private(_file: &File) -> io::Result<()> {
    Ok(())
}

/// Makes a junction: a symlink needs a privilege a player does not have.
pub fn link_dir(link: &Path, target: &Path) -> io::Result<()> {
    let data = junction_data(target)?;
    fs::create_dir(link)?;
    let made = OpenOptions::new()
        .write(true)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(link)
        .and_then(|folder| {
            // SAFETY: the handle is open for writing for the whole call and `data` outlives it.
            unsafe {
                DeviceIoControl(
                    HANDLE(folder.as_raw_handle()),
                    FSCTL_SET_REPARSE_POINT,
                    Some(data.as_ptr().cast::<c_void>()),
                    data.len() as u32,
                    None,
                    0,
                    None,
                    None,
                )
            }
            .map_err(io::Error::from)
        });
    if made.is_err() {
        let _ = fs::remove_dir(link);
    }
    made
}

/// A `REPARSE_DATA_BUFFER` for a mount point: the target as the kernel writes it, then as people do.
fn junction_data(target: &Path) -> io::Result<Vec<u8>> {
    let written: Vec<u16> = target.as_os_str().encode_wide().collect();
    // As `canonicalize` gives it. After `\??\` it names nothing, and the junction is made all the same.
    let long: Vec<u16> = r"\\?\".encode_utf16().collect();
    let shown = written.strip_prefix(&*long).unwrap_or(&written).to_vec();
    let real: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
    let size = |units: usize| {
        u16::try_from(units * 2).map_err(|_| io::Error::other("the path is too long for a junction"))
    };
    let (real_size, shown_size) = (size(real.len())?, size(shown.len())?);
    // Four u16 of offsets and sizes, both texts, a zero after each.
    let body = size(4 + real.len() + 1 + shown.len() + 1)?;

    let mut data = Vec::new();
    data.extend(IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    for number in [body, 0, 0, real_size, real_size + 2, shown_size] {
        data.extend(number.to_le_bytes());
    }
    for unit in real.into_iter().chain(Some(0)).chain(shown).chain(Some(0)) {
        data.extend(unit.to_le_bytes());
    }
    Ok(data)
}

pub fn unlink_dir(link: &Path) -> io::Result<()> {
    fs::remove_dir(link)
}

fn volume_of(path: &Path) -> io::Result<PathBuf> {
    let path = wide(&fs::canonicalize(path)?);
    let mut volume = vec![0u16; path.len().max(64)];
    // SAFETY: `path` ends with a zero and the call is told the size of `volume` by its slice.
    unsafe { GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut volume) }?;
    Ok(path_from(&volume))
}

pub fn is_same_disk(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(volume_of(a)? == volume_of(b)?)
}

pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    let path = wide(path);
    let (mut free, mut total) = (0, 0);
    // SAFETY: `path` ends with a zero; both numbers live through the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), Some(&mut total), None) }?;
    Ok(DiskSpace { total, free })
}

pub fn long_path(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let text = path.to_string_lossy();
    if text.len() <= LONGEST_PLAIN_PATH || text.starts_with(r"\\?\") {
        return path;
    }
    match text.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}").into(),
        None => format!(r"\\?\{text}").into(),
    }
}

pub fn path_for_emulator(folder: &Path) -> String {
    let short = if folder.to_string_lossy().is_ascii() { None } else { short_path(folder) };
    short.unwrap_or_else(|| folder.to_owned()).to_string_lossy().replace('\\', "/")
}

/// `None`: the folder is not there, or its disk keeps no short names.
fn short_path(path: &Path) -> Option<PathBuf> {
    let path = wide(path);
    let mut short = vec![0u16; 32_768];
    // SAFETY: `path` ends with a zero and the call is told the size of `short` by its slice.
    let length = unsafe { GetShortPathNameW(PCWSTR(path.as_ptr()), Some(&mut short)) };
    (length > 0).then(|| path_from(&short))
}

pub fn path_identity(path: &Path) -> String {
    path.to_string_lossy().to_lowercase().replace('/', r"\")
}

pub fn names_another_place(name: &str) -> bool {
    name.contains(':') || name.starts_with(['/', '\\'])
}

pub fn lower_priority() {
    // SAFETY: gives a constant that stands for the calling thread; nothing to close.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the handle above is valid in this thread.
    // Refused: it only costs smoothness.
    let _ = unsafe { SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL) };
}
