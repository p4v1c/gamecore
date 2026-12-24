//! Ends the Bluetooth link of a pad, with the reason a pad takes for "switch yourself off". Left to the sleep
//! it ends another way, and an Xbox pad calls back at once and wakes the PC.

use std::{collections::BTreeSet, ffi::c_void, thread};

use windows::Win32::{
    Devices::Bluetooth::{
        BLUETOOTH_FIND_RADIO_PARAMS, BluetoothFindFirstRadio, BluetoothFindNextRadio, BluetoothFindRadioClose,
    },
    Foundation::{CloseHandle, HANDLE},
    System::IO::DeviceIoControl,
};

use crate::{Bluetooth, Result, WakePad, windows::bluetooth::WindowsBluetooth};

/// `bthioctl.h`: CTL_CODE(FILE_DEVICE_BLUETOOTH, BTH_IOCTL_BASE + 3, METHOD_BUFFERED, FILE_ANY_ACCESS).
const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;
const MOST_RADIOS: usize = 8;

/// All at once: Windows waits about 2 s.
pub fn disconnect(pads: &[WakePad]) -> Result<usize> {
    let known = pads.iter().filter(|pad| !pad.is_wired).filter_map(|pad| pad.address.clone());
    let addresses: BTreeSet<u64> =
        known.chain(xbox_pads()).filter_map(|address| number_of(&address)).collect();
    Ok(thread::scope(|scope| {
        let asked: Vec<_> =
            addresses.into_iter().map(|address| scope.spawn(move || disconnect_one(address))).collect();
        asked.into_iter().map(|answer| usize::from(answer.join().unwrap_or(false))).sum()
    }))
}

/// Windows' own driver hides the address of these: they look wired to whoever reads pads.
fn xbox_pads() -> Vec<String> {
    let paired = WindowsBluetooth.paired().unwrap_or_else(|error| {
        log::warn!("Bluetooth: the paired devices cannot be read: {error}");
        Vec::new()
    });
    let pads = paired.into_iter().filter(|device| device.is_connected && device.name.starts_with("Xbox "));
    pads.map(|device| device.address.to_string()).collect()
}

/// On whichever radio has the link.
fn disconnect_one(address: u64) -> bool {
    let radios = radios();
    let mut is_done = false;
    for radio in radios {
        let (input, size) = ((&raw const address).cast::<c_void>(), size_of::<u64>() as u32);
        let mut written = 0;
        // SAFETY: the radio is open; the address outlives the call and has the size given; nothing comes back.
        is_done |= unsafe {
            DeviceIoControl(
                radio,
                IOCTL_BTH_DISCONNECT_DEVICE,
                Some(input),
                size,
                None,
                0,
                Some(&raw mut written),
                None,
            )
        }
        .is_ok();
        // SAFETY: opened by `radios` for us, and not used after this.
        let _ = unsafe { CloseHandle(radio) };
    }
    if !is_done {
        log::warn!("a pad stays on: no radio ends its link");
    }
    is_done
}

/// Open: the caller closes them.
fn radios() -> Vec<HANDLE> {
    let asked = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
    let mut radio = HANDLE::default();
    // SAFETY: `asked` says its own size, and `radio` receives a handle that is ours.
    let Ok(search) = (unsafe { BluetoothFindFirstRadio(&raw const asked, &raw mut radio) }) else {
        return Vec::new();
    };
    let mut radios = vec![radio];
    while radios.len() < MOST_RADIOS {
        let mut radio = HANDLE::default();
        // SAFETY: the search is open, and `radio` receives a handle that is ours.
        if unsafe { BluetoothFindNextRadio(search, &raw mut radio) }.is_err() {
            break;
        }
        radios.push(radio);
    }
    // SAFETY: opened above, and not used after this.
    let _ = unsafe { BluetoothFindRadioClose(search) };
    radios
}

fn number_of(address: &str) -> Option<u64> {
    let digits = address.replace([':', '-'], "");
    (digits.len() == 12).then(|| u64::from_str_radix(&digits, 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R58
    #[test]
    fn an_address_becomes_the_number_windows_wants() {
        assert_eq!(number_of("02:00:00:00:00:aa"), Some(0x0200_0000_00aa));
        assert_eq!(number_of("0"), None);
        assert_eq!(number_of("zz:00:00:00:00:aa"), None);
    }
}
