//! External disks: what the page shows, mount and eject. Spec 02 §1.6.

mod links;
mod watch;

use std::time::Duration;

use platform::{Disk, DiskError, DiskHolder, SavesRisk};
use serde_json::{Value, json};

use crate::{
    App,
    foundation::{Error, errors::Result},
};

pub use watch::watch;

/// More than the system's own limits (10 s for the list, 30 s for the rest), which give a better reason.
const LIST_LIMIT: Duration = Duration::from_secs(12);
const ACT_LIMIT: Duration = Duration::from_secs(45);

const NO_PERMISSIONS: &str = "This disk has no POSIX permissions (exFAT/NTFS). ROMs are fine here — they are only ever read. Emulator saves are not: every file takes the mount's own uid and mode, so a Flatpak emulator cannot preserve permissions, cannot rely on a lock file, and has no atomic rename to fall back on if a write is interrupted. Keep saves on the internal disk.";
const NO_JOURNAL: &str = "This disk is FAT32 or exFAT, which keeps no journal. ROMs are fine here: they are only ever read. A save being written when the cable is pulled or the power goes can be lost. Keep saves on an NTFS disk.";

async fn list(app: &App) -> Result<Vec<Disk>> {
    let disks = app.machine.disks.clone();
    app.workers.run("disks", LIST_LIMIT, move || disks.list()).await
}

/// Every external disk, mounted or not. Empty when the system does not say.
pub async fn describe_all(app: &App) -> Vec<Value> {
    let of_worker = app.clone();
    let describe = move || {
        let live = of_worker.machine.disks.list()?;
        Ok::<_, Error>(live.iter().map(|disk| describe(&of_worker, disk, &live)).collect())
    };
    app.workers.run("disks", LIST_LIMIT, describe).await.unwrap_or_else(|error| {
        log::warn!("the disks cannot be listed: {}", error.words());
        Vec::new()
    })
}

fn describe(app: &App, disk: &Disk, live: &[Disk]) -> Value {
    let slug = links::slug(&app.paths, disk, live);
    let stable_path =
        if slug.is_empty() { String::new() } else { app.paths.volumes().join(&slug).display().to_string() };
    let risk = app.machine.disks.saves_risk(&disk.fstype);
    json!({
        "name": disk.name,
        "device": disk.device,
        "label": disk.label,
        "uuid": disk.uuid,
        "fstype": disk.fstype,
        "size": disk.size,
        "mountpoint": mountpoint_text(disk),
        "mounted": disk.mountpoint.is_some(),
        "slug": slug,
        "stable_path": stable_path,
        "keeps_permissions": risk.is_none(),
        "saves_warning": match risk {
            None => "",
            Some(SavesRisk::NoPermissions) => NO_PERMISSIONS,
            Some(SavesRisk::NoJournal) => NO_JOURNAL,
        },
    })
}

fn mountpoint_text(disk: &Disk) -> String {
    disk.mountpoint.as_deref().map(|place| place.display().to_string()).unwrap_or_default()
}

async fn find(app: &App, device: &str) -> Result<Disk> {
    let found =
        list(app).await?.into_iter().find(|disk| app.machine.disks.is_same_device(&disk.device, device));
    // Pulled between the page and the button.
    found.ok_or_else(|| Error::not_found(format!("{device} is not attached")))
}

/// Gives the mount point, or the words of the system.
pub async fn mount(app: &App, device: String) -> Result<String> {
    let disk = find(app, &device).await?;
    if disk.mountpoint.is_some() {
        return Ok(mountpoint_text(&disk));
    }
    let disks = app.machine.disks.clone();
    let asked = disk.device.clone();
    let mount = move || Ok::<_, Error>(disks.mount(&asked));
    let answer = app.workers.run("disks", ACT_LIMIT, mount).await?;
    answer.map_err(|error| Error::unavailable(words(&error, &disk.device)))
}

/// Writes what is waiting and lets the cable be pulled. A disk in use keeps its link.
pub async fn eject(app: &App, device: String) -> Result<String> {
    let disk = find(app, &device).await?;
    if disk.mountpoint.is_none() {
        return Ok("not mounted".to_owned());
    }
    let device = disk.device.clone();
    let of_worker = app.clone();
    let eject = move || {
        let answer = of_worker.machine.disks.eject(&disk.device);
        if answer.is_ok() {
            links::unlink(&of_worker.paths, &disk);
        }
        Ok::<_, Error>(answer)
    };
    let answer = app.workers.run("disks", ACT_LIMIT, eject).await?;
    app.library.lists.forget_all();
    answer.map_err(|error| Error::conflict(words(&error, &device)))
}

fn words(error: &DiskError, device: &str) -> String {
    match error {
        DiskError::Busy(holder) => {
            let reason = match holder {
                DiskHolder::Program => "a program is using it".to_owned(),
                DiskHolder::System => "Windows is using it".to_owned(),
                DiskHolder::Driver => "a driver refused".to_owned(),
                DiskHolder::Unknown(None) => "Windows refused".to_owned(),
                DiskHolder::Unknown(Some(code)) => format!("Windows refused (code {code})"),
            };
            format!("{device} is busy: {reason}. Close what is reading it, then eject again.")
        }
        DiskError::NoLetter => {
            "Windows gave this disk no drive letter. Assign one in Disk Management.".to_owned()
        }
        DiskError::NotEjectable => format!("{device} is not a disk Windows can eject"),
        DiskError::Refused(words) => words.clone(),
        DiskError::TimedOut => format!("{device} did not answer in time. Try again."),
    }
}

#[cfg(test)]
mod tests;
