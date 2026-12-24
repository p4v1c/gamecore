//! Ends the link of one device. Windows shows no call for it; this is the one of its own driver.

use std::ffi::c_void;

use windows::Win32::{
    Devices::Bluetooth::{
        BLUETOOTH_FIND_RADIO_PARAMS, BluetoothFindFirstRadio, BluetoothFindNextRadio, BluetoothFindRadioClose,
    },
    Foundation::{CloseHandle, HANDLE},
    System::IO::DeviceIoControl,
};

use crate::Mac;

/// `bthioctl.h`: CTL_CODE(FILE_DEVICE_BLUETOOTH, BTH_IOCTL_BASE + 3, METHOD_BUFFERED, FILE_ANY_ACCESS).
const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;
const MOST_RADIOS: usize = 8;

/// On whichever radio has the link. False: none of them ended it.
pub fn end(address: &Mac) -> bool {
    let address = number_of(address);
    let mut is_done = false;
    for radio in radios() {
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

fn number_of(address: &Mac) -> u64 {
    // A `Mac` is six pairs of hexadecimal digits.
    u64::from_str_radix(&address.as_str().replace(':', ""), 16).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_becomes_the_number_windows_wants() {
        assert_eq!(number_of(&"02:00:00:00:00:aa".parse().unwrap()), 0x0200_0000_00aa);
    }
}
