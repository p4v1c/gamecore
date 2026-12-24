//! External disks. Never the system's own: the screen has an Eject button. Spec 02 §1.6, §5.

use std::path::PathBuf;

use crate::Result;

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
}
