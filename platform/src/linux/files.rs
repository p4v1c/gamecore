//! Linux: what `crate::files` leaves to the system.

use std::{
    fs::{self, File, Permissions},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use crate::files::DiskSpace;

/// As `nice` does by default.
const BACKGROUND: i32 = 10;

pub fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// The rename itself reaches the disk.
pub fn flush_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}

pub fn read_shared(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

pub fn make_private(file: &File) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(0o600))
}

/// An open file can always be deleted here.
pub fn is_held(_error: &io::Error) -> bool {
    false
}

pub fn link_dir(link: &Path, target: &Path) -> io::Result<()> {
    symlink(target, link)
}

pub fn unlink_dir(link: &Path) -> io::Result<()> {
    fs::remove_file(link)
}

pub fn is_same_disk(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(fs::metadata(a)?.dev() == fs::metadata(b)?.dev())
}

pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    let disk = rustix::fs::statvfs(path)?;
    Ok(DiskSpace { total: disk.f_blocks * disk.f_frsize, free: disk.f_bavail * disk.f_frsize })
}

pub fn long_path(path: &Path) -> PathBuf {
    path.to_owned()
}

pub fn path_for_emulator(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

pub fn path_identity(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn names_another_place(name: &str) -> bool {
    name.starts_with('/')
}

pub fn lower_priority() {
    // Without a process: this thread alone. Refused: it only costs smoothness.
    let _ = rustix::process::setpriority_process(None, BACKGROUND);
}
