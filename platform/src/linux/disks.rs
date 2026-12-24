//! Linux: disks, listed by `lsblk` and mounted by `udisksctl`, which needs no root.

use std::{path::PathBuf, time::Duration};

use serde_json::Value;

use super::session;
use crate::{Disk, DiskError, Disks, Error, Result, SavesRisk, ask};

const COLUMNS: &str = "NAME,PATH,LABEL,UUID,FSTYPE,MOUNTPOINT,RM,HOTPLUG,SIZE,TYPE";
/// `lsblk` reads what udev knows. It waits only for a disk that is dying.
const LIST_LIMIT: Duration = Duration::from_secs(10);
/// An unmount writes everything that is waiting, to a slow stick.
const UDISKS_LIMIT: Duration = Duration::from_secs(30);
const LONGEST_COMPLAINT: usize = 200;

/// What can hold games. Not swap, LVM nor an empty partition.
const MOUNTABLE: [&str; 14] = [
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "exfat", "ntfs", "ntfs3", "vfat", "msdos", "fuseblk",
    "iso9660", "udf",
];
const WITHOUT_PERMISSIONS: [&str; 6] = ["exfat", "ntfs", "ntfs3", "vfat", "msdos", "fuseblk"];

#[derive(Default)]
pub struct LinuxDisks;

impl Disks for LinuxDisks {
    fn list(&self) -> Result<Vec<Disk>> {
        let answer = ask(session::command("lsblk").args(["-J", "-o", COLUMNS]), LIST_LIMIT)?;
        if !answer.is_success() {
            return Err(Error::other(answer.complaint()));
        }
        read_list(&answer.stdout)
    }

    fn mount(&self, device: &str) -> std::result::Result<String, DiskError> {
        udisks("mount", device)
    }

    fn eject(&self, device: &str) -> std::result::Result<String, DiskError> {
        udisks("unmount", device)
    }

    fn is_same_device(&self, a: &str, b: &str) -> bool {
        a == b
    }

    fn saves_risk(&self, fstype: &str) -> Option<SavesRisk> {
        WITHOUT_PERMISSIONS.contains(&fstype).then_some(SavesRisk::NoPermissions)
    }
}

fn udisks(action: &str, device: &str) -> std::result::Result<String, DiskError> {
    let mut command = session::command("systemd-run");
    command.args(in_the_session(action, device));
    let answer = ask(&mut command, UDISKS_LIMIT).map_err(|error| match error {
        Error::TimedOut => DiskError::TimedOut,
        other => DiskError::Refused(format!("udisksctl: {other}")),
    })?;
    if answer.is_success() {
        return Ok(answer.stdout.trim().to_owned());
    }
    let said = if answer.stderr.trim().is_empty() { &answer.stdout } else { &answer.stderr };
    Err(DiskError::Refused(match said.trim().lines().last() {
        Some(line) => line.chars().take(LONGEST_COMPLAINT).collect(),
        None => format!("udisksctl {action} failed ({})", answer.code.unwrap_or(-1)),
    }))
}

/// The server is a system unit, which polkit takes for nobody at the PC: it would want a password to mount.
/// A unit of the player's own manager is taken for the player in front of the screen.
fn in_the_session<'a>(action: &'a str, device: &'a str) -> [&'a str; 11] {
    [
        "--user",
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        "--setenv=LC_ALL=C.UTF-8",
        "udisksctl",
        action,
        "--no-user-interaction",
        "-b",
        device,
    ]
}

/// Only what can be unplugged: the disk of the system has a label and a mount point too, and the page has an
/// Eject button.
fn read_list(answer: &str) -> Result<Vec<Disk>> {
    let answer: Value =
        serde_json::from_str(answer).map_err(|error| Error::other(format!("lsblk: {error}")))?;
    let mut disks = Vec::new();
    for node in children(&answer, "blockdevices") {
        add(node, false, &mut disks);
    }
    Ok(disks)
}

fn children<'a>(node: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    node.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// Whether it can be unplugged is said of a disk, and true of its partitions. Some sticks have none.
fn add(node: &Value, is_external: bool, disks: &mut Vec<Disk>) {
    let text = |key: &str| node.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    // Old versions write "0" and "1".
    let is_true = |key: &str| matches!(node.get(key), Some(Value::Bool(true))) || text(key) == "1";
    let is_external = is_external || is_true("rm") || is_true("hotplug");
    let (name, fstype, mountpoint) = (text("name"), text("fstype"), text("mountpoint"));
    if is_external && MOUNTABLE.contains(&fstype.as_str()) {
        let path = text("path");
        disks.push(Disk {
            device: if path.is_empty() { format!("/dev/{name}") } else { path },
            name,
            label: text("label"),
            uuid: text("uuid"),
            fstype,
            size: text("size"),
            mountpoint: (!mountpoint.is_empty()).then(|| PathBuf::from(mountpoint)),
        });
    }
    for child in children(node, "children") {
        add(child, is_external, disks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"blockdevices": [
        {"name":"sda","path":"/dev/sda","label":null,"uuid":null,"fstype":null,"mountpoint":null,"rm":true,"hotplug":true,"size":"57.3G","type":"disk","children":[
            {"name":"sda1","path":"/dev/sda1","label":"ROMS","uuid":"A4E2-19F7","fstype":"exfat","mountpoint":"/run/media/player/ROMS","rm":false,"hotplug":false,"size":"57G","type":"part"},
            {"name":"sda2","path":"/dev/sda2","label":null,"uuid":"x","fstype":"swap","mountpoint":null,"rm":true,"hotplug":true,"size":"1G","type":"part"},
            {"name":"sda3","path":"/dev/sda3","label":null,"uuid":null,"fstype":null,"mountpoint":null,"rm":true,"hotplug":true,"size":"1G","type":"part"}]},
        {"name":"sdb","path":null,"label":null,"uuid":"1111","fstype":"vfat","mountpoint":null,"rm":"1","hotplug":"1","size":null,"type":"disk"},
        {"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"uuid":null,"fstype":null,"mountpoint":null,"rm":false,"hotplug":false,"size":"1T","type":"disk","children":[
            {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","label":"system","uuid":"y","fstype":"ext4","mountpoint":"/","rm":false,"hotplug":false,"size":"1T","type":"part"}]}]}"#;

    // spec 02 R40, R41, R42
    #[test]
    fn only_what_can_be_unplugged_and_read_is_listed() {
        let disks = read_list(ANSWER).unwrap();
        let shown: Vec<_> = disks.iter().map(|disk| (disk.device.as_str(), disk.label.as_str())).collect();
        assert_eq!(shown, [("/dev/sda1", "ROMS"), ("/dev/sdb", "")]);
        assert_eq!(disks[0].mountpoint.as_deref(), Some("/run/media/player/ROMS".as_ref()));
        assert_eq!((&disks[1].mountpoint, disks[1].size.as_str()), (&None, ""));
    }

    #[test]
    fn a_mount_is_asked_by_the_player_s_session_and_not_by_the_server_s() {
        let words = in_the_session("mount", "/dev/sda1").join(" ");
        assert!(words.starts_with("--user "), "{words}");
        assert!(words.ends_with(" udisksctl mount --no-user-interaction -b /dev/sda1"), "{words}");
    }

    // spec 02 R41
    #[test]
    fn an_answer_that_is_not_json_is_an_error_and_not_an_empty_pc() {
        assert!(read_list("lsblk: failed").is_err());
        assert!(read_list("{}").unwrap().is_empty());
        assert!(read_list(r#"{"blockdevices": null}"#).unwrap().is_empty());
    }

    #[test]
    fn a_disk_without_permissions_is_no_place_for_saves() {
        assert_eq!(LinuxDisks.saves_risk("exfat"), Some(SavesRisk::NoPermissions));
        assert_eq!(LinuxDisks.saves_risk("ext4"), None);
    }
}
