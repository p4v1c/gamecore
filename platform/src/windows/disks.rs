//! Windows: the disks that can be unplugged and have a letter, and "Safely remove". Windows mounts a disk by
//! itself, so one that is listed is mounted.

use std::{
    env,
    ffi::c_void,
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::PathBuf,
};

use windows::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_Get_Parent, CM_Request_Device_EjectW, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
            HDEVINFO, PNP_VETO_TYPE, PNP_VetoDevice, PNP_VetoDriver, PNP_VetoLegacyDevice,
            PNP_VetoLegacyDriver, PNP_VetoOutstandingOpen, PNP_VetoWindowsApp, PNP_VetoWindowsService,
            SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
            SetupDiGetDeviceInterfaceDetailW,
        },
        Foundation::HANDLE,
        Storage::FileSystem::{
            FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
            GetVolumeInformationW,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY},
        },
    },
    core::{HSTRING, PCWSTR},
};

use crate::{Disk, DiskError, DiskHolder, Disks, Error, Result, SavesRisk};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
/// FireWire, USB, SD and MMC: a USB hard disk calls itself "fixed", and only its bus tells.
const EXTERNAL_BUSES: [u32; 4] = [4, 7, 12, 13];
/// Of the bus in a `STORAGE_DEVICE_DESCRIPTOR`.
const BUS_OFFSET: usize = 28;
/// NTFS keeps a journal.
const WITHOUT_JOURNAL: [&str; 5] = ["exfat", "fat32", "fat", "vfat", "msdos"];
/// Longest name Windows gives a volume or a file system, and the zero.
const NAME_UNITS: usize = 261;
/// Bytes for the path of a device, in whole `u32` so that the structure is aligned.
const DETAIL_BYTES: usize = 1024;

#[derive(Default)]
pub struct WindowsDisks;

impl Disks for WindowsDisks {
    fn list(&self) -> Result<Vec<Disk>> {
        // SAFETY: takes nothing and only reads.
        let letters = unsafe { GetLogicalDrives() };
        if letters == 0 {
            return Err(Error::other(windows::core::Error::from_thread()));
        }
        let system = env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
        let present = (b'A'..=b'Z').enumerate().filter(|(bit, _)| letters & (1 << bit) != 0);
        let names = present.map(|(_, letter)| format!("{}:", char::from(letter)));
        Ok(names
            .filter(|name| !name.eq_ignore_ascii_case(&system))
            .filter_map(|name| describe(&name))
            .collect())
    }

    /// Only a letter is missing, and it is given in Disk Management.
    fn mount(&self, _device: &str) -> std::result::Result<String, DiskError> {
        Err(DiskError::NoLetter)
    }

    /// Writes what is waiting and dismounts. Refused while something has a file open.
    fn eject(&self, device: &str) -> std::result::Result<String, DiskError> {
        let disk = device_instance(device).ok_or(DiskError::NotEjectable)?;
        let mut parent = 0;
        // SAFETY: `parent` lives through the call.
        let answer = unsafe { CM_Get_Parent(&raw mut parent, disk, 0) };
        let target = if answer == CR_SUCCESS { parent } else { disk };
        let mut veto = PNP_VETO_TYPE::default();
        let mut name = [0u16; 260];
        // SAFETY: both buffers live through the call, and the slice carries its own length.
        let answer =
            unsafe { CM_Request_Device_EjectW(target, Some(&raw mut veto), Some(name.as_mut_slice()), 0) };
        if answer == CR_SUCCESS && veto.0 == 0 {
            return Ok("Safe to unplug".to_owned());
        }
        Err(DiskError::Busy(holder_of(veto, answer.0)))
    }

    fn is_same_device(&self, a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
    }

    fn saves_risk(&self, fstype: &str) -> Option<SavesRisk> {
        WITHOUT_JOURNAL.contains(&fstype).then_some(SavesRisk::NoJournal)
    }
}

/// `answer`: the code for a veto that names nobody. The present edition had one name for another's number.
#[expect(non_upper_case_globals, reason = "the names Windows gives them")]
fn holder_of(veto: PNP_VETO_TYPE, answer: u32) -> DiskHolder {
    match veto {
        // The driver of a disk says the second for a file that is still open.
        PNP_VetoOutstandingOpen | PNP_VetoDevice | PNP_VetoWindowsApp => DiskHolder::Program,
        PNP_VetoWindowsService => DiskHolder::System,
        PNP_VetoDriver | PNP_VetoLegacyDriver => DiskHolder::Driver,
        PNP_VetoLegacyDevice => DiskHolder::Unknown(None),
        _ => DiskHolder::Unknown(Some(answer)),
    }
}

/// `None`: a disk of the PC itself, a network drive, or a card reader without a card.
fn describe(letter: &str) -> Option<Disk> {
    let root = format!("{letter}\\");
    let root_name = HSTRING::from(&root);
    // SAFETY: the name ends with a zero and lives through the call.
    let kind = unsafe { GetDriveTypeW(&root_name) };
    let may_be_external = kind == DRIVE_REMOVABLE || kind == DRIVE_FIXED;
    if !may_be_external || !is_external(kind, bus_of(letter)) {
        return None;
    }
    let (mut label, mut fstype, mut serial) = ([0u16; NAME_UNITS], [0u16; NAME_UNITS], 0);
    // SAFETY: the name ends with a zero, the buffers live through the call and carry their own length.
    unsafe {
        GetVolumeInformationW(
            &root_name,
            Some(label.as_mut_slice()),
            Some(&raw mut serial),
            None,
            None,
            Some(fstype.as_mut_slice()),
        )
    }
    .ok()?;
    let fstype = text_of(&fstype).to_lowercase();
    if fstype.is_empty() {
        return None;
    }
    let mut size = 0;
    // SAFETY: the name ends with a zero, and `size` lives through the call.
    let answer = unsafe { GetDiskFreeSpaceExW(&root_name, None, Some(&raw mut size), None) };
    Some(Disk {
        name: letter.to_owned(),
        device: letter.to_owned(),
        label: text_of(&label),
        uuid: format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF),
        fstype,
        size: size_text(if answer.is_ok() { size } else { 0 }),
        mountpoint: Some(PathBuf::from(root)),
    })
}

fn text_of(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

fn is_external(kind: u32, bus: u32) -> bool {
    kind == DRIVE_REMOVABLE || (kind == DRIVE_FIXED && EXTERNAL_BUSES.contains(&bus))
}

/// `465.8G`, as `lsblk` writes it on the other system.
fn size_text(bytes: u64) -> String {
    let mut size = bytes as f64;
    if size < 1024.0 {
        return format!("{bytes}B");
    }
    for unit in ["K", "M", "G"] {
        size /= 1024.0;
        if size < 1024.0 {
            return format!("{size:.1}{unit}");
        }
    }
    format!("{:.1}T", size / 1024.0)
}

/// For questions only: without any right on the content, so that no administrator is needed.
fn open(path: &str) -> Option<File> {
    let shared = (FILE_SHARE_READ | FILE_SHARE_WRITE).0;
    OpenOptions::new().access_mode(0).share_mode(shared).open(path).ok()
}

fn ask_device(device: &File, code: u32, question: &[u8], answer: &mut [u8]) -> Option<usize> {
    let mut length = 0;
    let question_at = (!question.is_empty()).then(|| question.as_ptr().cast::<c_void>());
    // SAFETY: the handle is open for the whole call; both buffers outlive it and are given with their sizes.
    unsafe {
        DeviceIoControl(
            HANDLE(device.as_raw_handle()),
            code,
            question_at,
            question.len() as u32,
            Some(answer.as_mut_ptr().cast::<c_void>()),
            answer.len() as u32,
            Some(&raw mut length),
            None,
        )
    }
    .ok()?;
    Some(length as usize)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

/// 0 when Windows does not say.
fn bus_of(letter: &str) -> u32 {
    // `StorageDeviceProperty`, `PropertyStandardQuery`: a `STORAGE_PROPERTY_QUERY` of zeros.
    let mut answer = [0; 1024];
    open(&format!(r"\\.\{letter}"))
        .and_then(|volume| ask_device(&volume, IOCTL_STORAGE_QUERY_PROPERTY, &[0; 12], &mut answer))
        .and_then(|length| u32_at(answer.get(..length)?, BUS_OFFSET))
        .unwrap_or(0)
}

/// Kind and number: a volume and the disk it is on give the same.
fn device_number(path: &str) -> Option<(u32, u32)> {
    let mut answer = [0; 12];
    let length = ask_device(&open(path)?, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut answer)?;
    let answer = answer.get(..length)?;
    Some((u32_at(answer, 0)?, u32_at(answer, 4)?))
}

struct DeviceList(HDEVINFO);

impl Drop for DeviceList {
    fn drop(&mut self) {
        // SAFETY: the list is ours, and nothing uses it any more.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

/// The disk that holds this letter, as Windows' device tree knows it.
fn device_instance(letter: &str) -> Option<u32> {
    let wanted = device_number(&format!(r"\\.\{letter}"))?;
    let class = GUID_DEVINTERFACE_DISK;
    // SAFETY: the class outlives the call, which reads nothing else of ours.
    let list = unsafe {
        SetupDiGetClassDevsW(
            Some(&raw const class),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    let list = DeviceList(list.ok()?);
    for index in 0.. {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: the list is open, and `interface` says its own size and lives through the call.
        unsafe { SetupDiEnumDeviceInterfaces(list.0, None, &raw const class, index, &raw mut interface) }
            .ok()?;
        if let Some((path, instance)) = interface_detail(&list, &interface)
            && device_number(&path) == Some(wanted)
        {
            return Some(instance);
        }
    }
    None
}

/// The path of a disk, and its place in the device tree.
fn interface_detail(list: &DeviceList, interface: &SP_DEVICE_INTERFACE_DATA) -> Option<(String, u32)> {
    let mut detail = [0u32; DETAIL_BYTES / size_of::<u32>()];
    // The size of the fixed part: 8 on 64 bits, with its padding.
    *detail.first_mut()? = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    let mut device = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
    // SAFETY: `detail` is aligned for the structure, begins with its size and is given with its own; all the
    // rest lives through the call.
    unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            list.0,
            interface,
            Some(detail.as_mut_ptr().cast()),
            DETAIL_BYTES as u32,
            None,
            Some(&raw mut device),
        )
    }
    .ok()?;
    // The path follows the size.
    let units: Vec<u16> =
        detail.iter().skip(1).flat_map(|pair| [*pair as u16, (*pair >> 16) as u16]).collect();
    Some((text_of(&units), device.DevInst))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R42
    #[test]
    fn a_usb_hard_disk_calls_itself_fixed_and_is_external() {
        assert!(is_external(DRIVE_REMOVABLE, 0));
        for bus in EXTERNAL_BUSES {
            assert!(is_external(DRIVE_FIXED, bus));
        }
        // SATA, NVMe, and a bus Windows does not name.
        for bus in [11, 17, 0] {
            assert!(!is_external(DRIVE_FIXED, bus));
        }
    }

    // spec 02 R42
    #[test]
    fn the_system_drive_is_never_listed() {
        let system = env::var("SystemDrive").unwrap();
        let disks = WindowsDisks.list().unwrap();
        assert!(disks.iter().all(|disk| !disk.device.eq_ignore_ascii_case(&system)), "{disks:?}");
    }

    #[test]
    fn sizes_are_written_as_on_the_other_system() {
        for (bytes, wanted) in [(0, "0B"), (500_107_862_016, "465.8G"), (2_000_398_934_016, "1.8T")] {
            assert_eq!(size_text(bytes), wanted);
        }
    }

    #[test]
    fn the_one_who_refuses_an_eject_is_named() {
        for (veto, wanted) in [
            (5, DiskHolder::Program),
            (6, DiskHolder::Program),
            (4, DiskHolder::System),
            (7, DiskHolder::Driver),
            (1, DiskHolder::Unknown(None)),
            (0, DiskHolder::Unknown(Some(23))),
        ] {
            assert_eq!(holder_of(PNP_VETO_TYPE(veto), 23), wanted, "{veto}");
        }
    }
}
