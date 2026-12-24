//! External disks. Never the system's own: the screen has an Eject button. Spec 02 §1.6, §5.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use crate::{Result, files};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub name: String,
    pub device: String,
    pub label: String,
    pub uuid: String,
    /// Lower case.
    pub fstype: String,
    /// As the system writes it: `57.3G`.
    pub size: String,
    pub mountpoint: Option<PathBuf>,
}

/// Why a disk is no place for saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavesRisk {
    /// Linux: no POSIX permissions.
    NoPermissions,
    /// Windows: no journal.
    NoJournal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskHolder {
    Program,
    System,
    Driver,
    Unknown(Option<u32>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskError {
    Busy(DiskHolder),
    /// Windows: the disk has no letter, or is not one Windows can eject.
    NoLetter,
    NotEjectable,
    /// The last line of the system's tool.
    Refused(String),
    TimedOut,
}

pub trait Disks: Send + Sync {
    fn list(&self) -> Result<Vec<Disk>>;
    /// Gives the mount point, or the words of the system.
    fn mount(&self, device: &str) -> std::result::Result<String, DiskError>;
    fn eject(&self, device: &str) -> std::result::Result<String, DiskError>;
    /// Case is ignored on Windows.
    fn is_same_device(&self, a: &str, b: &str) -> bool;
    fn saves_risk(&self, fstype: &str) -> Option<SavesRisk>;

    /// Copies a file of any size to `to`, with its date and rights. Under another name until it is whole: a
    /// copy cut short is never taken for the file. Nothing is written over.
    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (files::long_path(from), files::long_path(to));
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
            files::replace_file(Path::new(&unfinished), &to)
        })();
        if copied.is_err() {
            let _ = fs::remove_file(&unfinished);
        }
        copied
    }
}
