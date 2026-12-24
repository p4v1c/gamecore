//! The disks of `contract/fake-pc.json`. Their files are in `<sandbox>/disk` and `<sandbox>/disk-2`, so that
//! a link to them leads somewhere. `POST /api/dev/disk-plugged` and `/api/dev/disk-pulled` move the first.

use std::{
    fs,
    sync::{Arc, Mutex},
};

use super::controls::{Controls, lock};
use crate::{Disk, DiskError, DiskHolder, Disks, Os, Result, SavesRisk};

pub struct FakeDisks {
    controls: Arc<Controls>,
    disks: Arc<Mutex<Vec<Disk>>>,
}

fn first_disk(controls: &Controls) -> Disk {
    let (name, device) = match controls.system {
        Os::Linux => ("sdx1", "/dev/sdx1"),
        Os::Windows => ("R:", "R:"),
    };
    Disk {
        name: name.to_owned(),
        device: device.to_owned(),
        label: "Roms Disk".to_owned(),
        uuid: "0A1B-2C3D".to_owned(),
        fstype: "exfat".to_owned(),
        size: "465.8G".to_owned(),
        mountpoint: Some(controls.sandbox.join("disk")),
    }
}

/// Not mounted. Windows would not list it: it has no letter.
fn second_disk() -> Disk {
    Disk {
        name: "sdy1".to_owned(),
        device: "/dev/sdy1".to_owned(),
        label: String::new(),
        uuid: "11112222-3333".to_owned(),
        fstype: "ext4".to_owned(),
        size: "29.7G".to_owned(),
        mountpoint: None,
    }
}

impl FakeDisks {
    pub fn new(controls: &Arc<Controls>) -> Self {
        for folder in ["disk", "disk-2"] {
            // Never the sandbox itself: when it is not there, the server must say so.
            let _ = fs::create_dir(controls.sandbox.join(folder));
        }
        let mut present = vec![first_disk(controls)];
        if controls.system == Os::Linux {
            present.push(second_disk());
        }
        let disks = Arc::new(Mutex::new(present));
        let (plugged, disk) = (disks.clone(), first_disk(controls));
        controls.on("disk-plugged", serde_json::Value::Null, move |_| {
            let mut present = lock(&plugged);
            present.retain(|other| other.device != disk.device);
            present.insert(0, disk.clone());
            Ok(())
        });
        let (pulled, device) = (disks.clone(), first_disk(controls).device);
        controls.on("disk-pulled", serde_json::Value::Null, move |_| {
            lock(&pulled).retain(|disk| disk.device != device);
            Ok(())
        });
        Self { controls: controls.clone(), disks }
    }

    fn set_mounted(&self, device: &str, is_mounted: bool) -> String {
        let folder = if device == second_disk().device { "disk-2" } else { "disk" };
        let folder = self.controls.sandbox.join(folder);
        for disk in lock(&self.disks).iter_mut().filter(|disk| disk.device == device) {
            disk.mountpoint = is_mounted.then(|| folder.clone());
        }
        folder.display().to_string()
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
        let place = self.set_mounted(device, true);
        Ok(format!("Mounted {device} at {place}"))
    }

    fn eject(&self, device: &str) -> std::result::Result<String, DiskError> {
        self.controls
            .act("disk ejects", format!("eject {device}"))
            .map_err(|_| DiskError::Busy(DiskHolder::Program))?;
        self.set_mounted(device, false);
        Ok(match self.controls.system {
            Os::Linux => format!("Unmounted {device}."),
            Os::Windows => "Safe to unplug".to_owned(),
        })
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
