//! One USB disk, whose files are in `<sandbox>/disk`.
//! `POST /api/dev/disk-plugged` and `/api/dev/disk-pulled` make it come and go.

use std::sync::{Arc, Mutex};

use super::controls::{Controls, lock};
use crate::{Disk, DiskError, DiskHolder, Disks, Os, Result, SavesRisk};

pub struct FakeDisks {
    controls: Arc<Controls>,
    disks: Arc<Mutex<Vec<Disk>>>,
}

fn usb_disk(controls: &Controls) -> Disk {
    let (name, device) = match controls.system {
        Os::Linux => ("sdb1", "/dev/sdb1"),
        Os::Windows => ("E:", "E:"),
    };
    Disk {
        name: name.to_owned(),
        device: device.to_owned(),
        label: "ROMS".to_owned(),
        uuid: "A4E2-19F7".to_owned(),
        fstype: "exfat".to_owned(),
        size: "57.3G".to_owned(),
        mountpoint: Some(controls.sandbox.join("disk")),
    }
}

impl FakeDisks {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let disks = Arc::new(Mutex::new(vec![usb_disk(controls)]));
        let (plugged, disk) = (disks.clone(), usb_disk(controls));
        controls.on("disk-plugged", serde_json::Value::Null, move |_| {
            *lock(&plugged) = vec![disk.clone()];
            Ok(())
        });
        let pulled = disks.clone();
        controls.on("disk-pulled", serde_json::Value::Null, move |_| {
            lock(&pulled).clear();
            Ok(())
        });
        Self { controls: controls.clone(), disks }
    }

    fn set_mounted(&self, device: &str, is_mounted: bool) {
        let folder = self.controls.sandbox.join("disk");
        for disk in lock(&self.disks).iter_mut().filter(|disk| disk.device == device) {
            disk.mountpoint = is_mounted.then(|| folder.clone());
        }
    }
}

impl Disks for FakeDisks {
    fn list(&self) -> Result<Vec<Disk>> {
        self.controls.check("disks")?;
        Ok(lock(&self.disks).clone())
    }

    fn mount(&self, device: &str) -> std::result::Result<String, DiskError> {
        self.controls
            .act("disks", format!("mount {device}"))
            .map_err(|error| DiskError::Refused(error.to_string()))?;
        self.set_mounted(device, true);
        Ok(self.controls.sandbox.join("disk").display().to_string())
    }

    fn eject(&self, device: &str) -> std::result::Result<String, DiskError> {
        self.controls
            .act("disks", format!("eject {device}"))
            .map_err(|_| DiskError::Busy(DiskHolder::Program))?;
        self.set_mounted(device, false);
        Ok("Safe to unplug".to_owned())
    }

    fn is_same_device(&self, a: &str, b: &str) -> bool {
        match self.controls.system {
            Os::Linux => a == b,
            Os::Windows => a.eq_ignore_ascii_case(b),
        }
    }

    fn saves_risk(&self, fstype: &str) -> Option<SavesRisk> {
        let risk = match self.controls.system {
            Os::Linux => SavesRisk::NoPermissions,
            Os::Windows => SavesRisk::NoJournal,
        };
        (fstype == "exfat").then_some(risk)
    }
}
