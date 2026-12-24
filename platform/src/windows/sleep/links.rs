//! Ends the Bluetooth link of the pads, with the reason a pad takes for "switch yourself off". Left to the
//! sleep it ends another way, and an Xbox pad calls back at once and wakes the PC.

use std::{collections::BTreeSet, thread};

use crate::{Bluetooth, BluetoothDevice, Mac, Result, WakePad, windows::bluetooth::WindowsBluetooth};

/// All at once: Windows waits about 2 s.
pub fn disconnect(pads: &[WakePad]) -> Result<usize> {
    let paired = WindowsBluetooth.paired().unwrap_or_else(|error| {
        log::warn!("Bluetooth: the paired devices cannot be read: {error}");
        Vec::new()
    });
    let addresses = to_switch_off(pads, &paired);
    Ok(thread::scope(|scope| {
        let asked: Vec<_> =
            addresses.iter().map(|address| scope.spawn(move || disconnect_one(address))).collect();
        asked.into_iter().map(|answer| usize::from(answer.join().unwrap_or(false))).sum()
    }))
}

/// Windows' own driver hides the address of an Xbox pad: it looks wired to whoever reads pads.
fn to_switch_off(pads: &[WakePad], paired: &[BluetoothDevice]) -> BTreeSet<Mac> {
    let known =
        pads.iter().filter(|pad| !pad.is_wired).filter_map(|pad| pad.address.as_deref()?.parse().ok());
    let xbox = paired.iter().filter(|device| device.is_connected && device.name.starts_with("Xbox "));
    known.chain(xbox.map(|device| device.address.clone())).collect()
}

fn disconnect_one(address: &Mac) -> bool {
    let is_done = WindowsBluetooth.disconnect(address).unwrap_or(false);
    if !is_done {
        log::warn!("a pad stays on: no radio ends its link");
    }
    is_done
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R58
    #[test]
    fn an_xbox_pad_is_switched_off_though_whoever_reads_pads_has_no_address_for_it() {
        let pad = |address: Option<&str>, is_wired| WakePad {
            address: address.map(str::to_owned),
            is_wired,
            vendor: 1,
            product: 1,
        };
        let device = |number: &str, name: &str, is_connected| BluetoothDevice {
            address: format!("02:00:00:00:00:{number}").parse().unwrap(),
            name: name.to_owned(),
            is_connected,
            is_paired: true,
        };
        let pads = [pad(Some("02:00:00:00:00:aa"), false), pad(None, true), pad(Some("nothing"), false)];
        let paired = [
            device("AA", "Wireless Controller", true),
            device("BB", "Xbox Wireless Controller", true),
            device("CC", "Xbox Wireless Controller", false),
            device("DD", "A speaker", true),
        ];
        let addresses = to_switch_off(&pads, &paired);
        let found: Vec<&str> = addresses.iter().map(Mac::as_str).collect();
        assert_eq!(found, ["02:00:00:00:00:AA", "02:00:00:00:00:BB"]);
    }
}
