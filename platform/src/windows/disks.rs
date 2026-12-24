//! Windows: disks. Not written yet: every answer is "unavailable".

use crate::{Disk, DiskError, Disks, Error, Result, SavesRisk};

#[derive(Default)]
pub struct WindowsDisks;

impl Disks for WindowsDisks {
    fn list(&self) -> Result<Vec<Disk>> {
        Err(Error::Unavailable)
    }

    fn mount(&self, _device: &str) -> std::result::Result<String, DiskError> {
        Err(DiskError::Refused(Error::Unavailable.to_string()))
    }

    fn eject(&self, _device: &str) -> std::result::Result<String, DiskError> {
        Err(DiskError::Refused(Error::Unavailable.to_string()))
    }

    fn is_same_device(&self, a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
    }

    fn saves_risk(&self, _fstype: &str) -> Option<SavesRisk> {
        None
    }
}
