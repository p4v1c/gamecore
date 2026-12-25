//! What the kernel knows of a pad and SDL does not say: `/sys/class/input` and its battery.
//! Spec 06 §1.1, §1.6.

use std::{
    fs,
    path::{Path, PathBuf},
};

use rustix::{
    fs::{Access, access},
    io::Errno,
};

use crate::{Battery, PadFacts, PadInfo, SdlVersion};

const INPUT_DEVICES: &str = "/sys/class/input";
/// The Xbox pads the PC pack makes from real ones during a game begin so. Counted, a copy took player 2.
pub(super) const VIRTUAL_PAD: &str = "gamecore-virtual-pad";
/// Escape to S: the test of udev for a keyboard. One made by Sunshine declares every code, those of a pad
/// too.
const KEYBOARD_KEYS: std::ops::RangeInclusive<usize> = 1..=31;

pub struct LinuxPadFacts {
    devices: PathBuf,
}

impl Default for LinuxPadFacts {
    fn default() -> Self {
        Self { devices: INPUT_DEVICES.into() }
    }
}

impl LinuxPadFacts {
    /// `/sys/class/input/event5/device`, for a pad the kernel drives.
    fn folder_of(&self, pad: &PadInfo) -> Option<PathBuf> {
        let node = Path::new(&pad.path).file_name()?.to_str()?;
        node.starts_with("event").then(|| self.devices.join(node).join("device"))
    }
}

impl PadFacts for LinuxPadFacts {
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery> {
        // The battery belongs to the device behind the input: a mouse's is never found from a pad.
        let supplies = self.folder_of(pad)?.join("device/power_supply");
        fs::read_dir(supplies).ok()?.flatten().find_map(|supply| read_battery(&supply.path()))
    }

    fn address_of(&self, pad: &PadInfo) -> Option<String> {
        Some(read_line(&self.folder_of(pad)?.join("uniq")))
    }

    fn is_ignored(&self, pad: &PadInfo) -> bool {
        let Some(folder) = self.folder_of(pad) else { return false };
        read_line(&folder.join("phys")).starts_with(VIRTUAL_PAD)
            || has_keyboard(&read_line(&folder.join("capabilities/key")))
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    fn reader_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1"),
            // SDL would take the place of the server's own answer to a stop.
            ("SDL_NO_SIGNAL_HANDLERS", "1"),
            // The kernel's drivers only, as before: SDL's own write to a Sony pad, which then speaks to the
            // interface in another language. The emulators choose for themselves.
            ("SDL_JOYSTICK_HIDAPI", "0"),
        ]
    }

    /// By name: the loader finds it. `sdl2` or `sdl2-compat`, whichever is installed.
    fn sdl_library(&self, version: SdlVersion) -> PathBuf {
        match version {
            SdlVersion::Sdl2 => "libSDL2-2.0.so.0".into(),
            SdlVersion::Sdl3 => "libSDL3.so.0".into(),
        }
    }

    fn refused_devices(&self) -> Option<(usize, usize)> {
        let nodes = fs::read_dir("/dev/input").ok()?.flatten();
        let nodes: Vec<_> =
            nodes.filter(|node| node.file_name().to_string_lossy().starts_with("event")).collect();
        // One that has just gone is no refusal.
        let refused = nodes.iter().filter(|node| access(node.path(), Access::READ_OK) == Err(Errno::ACCESS));
        Some((refused.count(), nodes.len()))
    }
}

/// Empty when it cannot be read.
fn read_line(file: &Path) -> String {
    fs::read_to_string(file).unwrap_or_default().trim().to_owned()
}

fn read_battery(supply: &Path) -> Option<Battery> {
    let percent: u8 = read_line(&supply.join("capacity")).parse().ok()?;
    let status = read_line(&supply.join("status"));
    let charging = (!status.is_empty()).then(|| ["Charging", "Full"].contains(&status.as_str()));
    Some(Battery { percent: percent.min(100), charging })
}

/// `bitmap`: words of 64 bits in hexadecimal, the highest first.
fn has_keyboard(bitmap: &str) -> bool {
    let lowest = bitmap.split_whitespace().next_back().and_then(|word| u64::from_str_radix(word, 16).ok());
    lowest.is_some_and(|word| KEYBOARD_KEYS.into_iter().all(|key| word >> key & 1 == 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bus, Counts, DeviceId};

    /// `event5` with what the kernel would say of it.
    fn kernel(files: &[(&str, &str)]) -> (tempfile::TempDir, LinuxPadFacts, PadInfo) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join("event5/device").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{text}\n")).unwrap();
        }
        let facts = LinuxPadFacts { devices: folder.path().to_owned() };
        let pad = PadInfo {
            device: DeviceId("/dev/input/event5".into()),
            name: "Wireless Controller".into(),
            vendor: 0x054c,
            product: 0x09cc,
            address: None,
            bus: Bus::Bluetooth,
            is_pad: true,
            has_guide: true,
            guid: String::new(),
            counts: Counts::default(),
            rest: vec![],
            path: "/dev/input/event5".into(),
            xinput_slot: None,
            battery: None,
        };
        (folder, facts, pad)
    }

    // spec 06 R40
    #[test]
    fn a_battery_is_the_one_of_the_pad_itself() {
        let supply = "device/power_supply/ps-controller-battery-02:00:00:00:00:01";
        let files = [(format!("{supply}/capacity"), "70"), (format!("{supply}/status"), "Discharging")];
        let (_folder, facts, pad) = kernel(&files.each_ref().map(|(name, text)| (name.as_str(), *text)));
        assert_eq!(facts.battery_of(&pad), Some(Battery { percent: 70, charging: Some(false) }));

        let full = [(format!("{supply}/capacity"), "100"), (format!("{supply}/status"), "Full")];
        let (_folder, facts, pad) = kernel(&full.each_ref().map(|(name, text)| (name.as_str(), *text)));
        assert_eq!(facts.battery_of(&pad).unwrap().charging, Some(true));

        let (_folder, facts, pad) = kernel(&[("device/power_supply/x/status", "Unknown")]);
        assert_eq!(facts.battery_of(&pad), None);
    }

    #[test]
    fn the_address_is_the_kernel_s() {
        let (_folder, facts, pad) = kernel(&[("uniq", "02:00:00:00:00:01")]);
        assert_eq!(facts.address_of(&pad).unwrap(), "02:00:00:00:00:01");
        let elsewhere = PadInfo { path: "/dev/hidraw3".into(), ..pad };
        assert_eq!(facts.address_of(&elsewhere), None);
    }

    // spec 06 R2, R3
    #[test]
    fn a_keyboard_that_declares_every_key_is_no_pad() {
        let (_folder, facts, pad) = kernel(&[("capabilities/key", "7fff ffffffffffffffff fffffffffffffffe")]);
        assert!(facts.is_ignored(&pad));
        let (_folder, facts, pad) = kernel(&[("capabilities/key", "7fdb000000000000 0 0 0 0")]);
        assert!(!facts.is_ignored(&pad));
    }

    // spec 06 R4
    #[test]
    fn a_copy_made_by_the_pc_pack_is_no_player() {
        let (_folder, facts, pad) = kernel(&[("phys", "gamecore-virtual-pad/0")]);
        assert!(facts.is_ignored(&pad));
    }
}
