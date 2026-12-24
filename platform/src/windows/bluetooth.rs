//! Windows: Bluetooth through WinRT, for the devices of the classic protocol and of Low Energy.
//!
//! Windows connects a paired device by itself when the device asks, and has no call to make it.

mod links;

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use windows::{
    Devices::{
        Bluetooth::{
            BluetoothAdapter as Adapter, BluetoothDevice as Classic, BluetoothLEDevice as LowEnergy,
        },
        Enumeration::{
            DeviceInformation, DeviceInformationUpdate, DevicePairingKinds, DevicePairingRequestedEventArgs,
            DeviceWatcher,
        },
    },
    Foundation::{Collections::IIterable, IReference, TypedEventHandler},
    core::{HSTRING, Interface, RuntimeType},
};

use super::{com, wifi::finish};
use crate::{Bluetooth, BluetoothDevice, Error, Mac, PairError, Result};

const ADDRESS: &str = "System.Devices.Aep.DeviceAddress";
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const PAIRED: &str = "System.Devices.Aep.IsPaired";

/// A device that sleeps, is far away, or waits for its own button.
const PAIRING: Duration = Duration::from_secs(25);

/// Where the last search saw each address: it is by this id that Windows pairs a device.
static IDS: LazyLock<Mutex<HashMap<Mac, HSTRING>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
pub struct WindowsBluetooth;

impl Bluetooth for WindowsBluetooth {
    fn paired(&self) -> Result<Vec<BluetoothDevice>> {
        paired()
    }

    fn scan(&self, time: Duration) -> Result<Vec<BluetoothDevice>> {
        com::ensure();
        // A search without one ends well and finds nothing.
        match Adapter::GetDefaultAsync().and_then(|asked| asked.join()) {
            // Windows gives no adapter, and no reason: there is none.
            Err(error) if error.code().is_ok() => return Err(Error::Unavailable),
            answer => answer.map_err(words)?,
        };
        let found = Arc::<Mutex<Vec<BluetoothDevice>>>::default();
        let watchers = [watch(false, &found)?, watch(true, &found)?];
        thread::sleep(time);
        for watcher in watchers {
            // One that has stopped by itself refuses.
            let _ = watcher.Stop();
        }
        Ok(lock(&found).clone())
    }

    fn pair(&self, address: &Mac) -> std::result::Result<bool, PairError> {
        let refused = |error: Error| PairError::Refused(error.to_string());
        let device = find(address).map_err(refused)?;
        let device = device.ok_or_else(|| {
            refused(Error::other("The device is not in range. Scan again with it in pairing mode."))
        })?;
        let status = ask_to_pair(&device).map_err(|error| refused(words(error)))?;
        pairing_outcome(status.ok_or(PairError::TimedOut)?)?;
        // It may have connected already.
        let is_it = |device: &BluetoothDevice| device.address == *address && device.is_connected;
        Ok(paired().is_ok_and(|devices| devices.iter().any(is_it)))
    }

    fn connect(&self, _address: &Mac) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn disconnect(&self, address: &Mac) -> Result<bool> {
        Ok(links::end(address))
    }

    fn forget(&self, address: &Mac) -> Result<()> {
        // One device can be paired by both protocols.
        for (info, _) in endpoints(true)?.iter().filter(|(_, device)| device.address == *address) {
            let unpair = || info.Pairing()?.UnpairAsync()?.join()?.Status();
            match unpair().map_err(words)?.0 {
                // Unpaired, and unpaired before.
                0 | 1 => {}
                status => {
                    return Err(Error::other(format!("Windows refused to unpair it (status {status})")));
                }
            }
        }
        Ok(())
    }
}

fn words(error: windows::core::Error) -> Error {
    Error::other(error.message())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn selector(is_low_energy: bool, is_paired: bool) -> windows::core::Result<HSTRING> {
    if is_low_energy {
        LowEnergy::GetDeviceSelectorFromPairingState(is_paired)
    } else {
        Classic::GetDeviceSelectorFromPairingState(is_paired)
    }
}

fn properties() -> IIterable<HSTRING> {
    vec![ADDRESS.into(), CONNECTED.into(), PAIRED.into()].into()
}

/// What Windows knows in that state, by both protocols. Its answer also has old devices in the other state,
/// which are left out: to unpair one of those changes nothing.
fn endpoints(is_paired: bool) -> Result<Vec<(DeviceInformation, BluetoothDevice)>> {
    com::ensure();
    let mut endpoints = Vec::new();
    for is_low_energy in [false, true] {
        let ask = || {
            let selector = selector(is_low_energy, is_paired)?;
            DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &properties())?.join()
        };
        for info in &ask().map_err(words)? {
            if let Some(device) = read(&info).filter(|device| device.is_paired == is_paired) {
                endpoints.push((info, device));
            }
        }
    }
    Ok(endpoints)
}

/// The paired devices, one for each address.
fn paired() -> Result<Vec<BluetoothDevice>> {
    let mut devices = Vec::<BluetoothDevice>::new();
    for (_, device) in endpoints(true)? {
        match devices.iter_mut().find(|known| known.address == device.address) {
            None => devices.push(device),
            // A pad can be there by both protocols, and is connected by one.
            Some(known) if !known.is_connected => *known = device,
            Some(_) => {}
        }
    }
    Ok(devices)
}

/// `None`: it gives no address.
fn read(info: &DeviceInformation) -> Option<BluetoothDevice> {
    let address: Mac = property::<HSTRING>(info, ADDRESS)?.to_string_lossy().parse().ok()?;
    Some(BluetoothDevice {
        address,
        name: info.Name().map(|name| name.to_string_lossy()).unwrap_or_default(),
        is_connected: property(info, CONNECTED).unwrap_or(false),
        is_paired: property(info, PAIRED).unwrap_or(false),
    })
}

fn property<T: RuntimeType + 'static>(info: &DeviceInformation, name: &str) -> Option<T> {
    let value = info.Properties().ok()?.Lookup(&name.into()).ok()?;
    value.cast::<IReference<T>>().ok()?.Value().ok()
}

fn watch(is_low_energy: bool, found: &Arc<Mutex<Vec<BluetoothDevice>>>) -> Result<DeviceWatcher> {
    let found = found.clone();
    let on_added = move |device: Option<DeviceInformation>| {
        let Some((id, device)) = device.as_ref().and_then(|info| Some((info.Id().ok()?, read(info)?))) else {
            return;
        };
        // The Low Energy devices without a name are phones and beacons.
        if device.is_paired || (is_low_energy && device.name.is_empty()) {
            return;
        }
        lock(&IDS).insert(device.address.clone(), id);
        let mut found = lock(&found);
        if found.iter().all(|known| known.address != device.address) {
            found.push(device);
        }
    };
    let start = || {
        let selector = selector(is_low_energy, false)?;
        let watcher =
            DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(&selector, &properties())?;
        watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, device| {
            on_added(device.cloned());
            Ok(())
        }))?;
        // Without this one `Added` stops.
        watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())))?;
        watcher.Start()?;
        Ok(watcher)
    };
    start().map_err(words)
}

fn find(address: &Mac) -> Result<Option<DeviceInformation>> {
    com::ensure();
    let id = lock(&IDS).get(address).cloned();
    if let Some(id) = id {
        let info = DeviceInformation::CreateFromIdAsync(&id).and_then(|asked| asked.join());
        return info.map(Some).map_err(words);
    }
    for is_paired in [true, false] {
        let found = endpoints(is_paired)?.into_iter().find(|(_, device)| device.address == *address);
        if let Some((info, _)) = found {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

/// Says yes to the question of Windows: the player has just chosen this device on the screen.
/// `None`: no answer in time.
fn ask_to_pair(device: &DeviceInformation) -> windows::core::Result<Option<i32>> {
    let pairing = device.Pairing()?.Custom()?;
    let token = pairing.PairingRequested(&TypedEventHandler::new(
        |_, question: windows::core::Ref<DevicePairingRequestedEventArgs>| question.ok()?.Accept(),
    ))?;
    // Not `ProvidePin`: nobody can type one here.
    let kinds = DevicePairingKinds::ConfirmOnly
        | DevicePairingKinds::DisplayPin
        | DevicePairingKinds::ConfirmPinMatch;
    let answer = pairing.PairAsync(kinds).and_then(|asked| finish(&asked, PAIRING));
    pairing.RemovePairingRequested(token)?;
    answer?.map(|answer| Ok(answer.Status()?.0)).transpose()
}

/// `DevicePairingResultStatus`.
fn pairing_outcome(status: i32) -> std::result::Result<(), PairError> {
    let why = match status {
        // Paired, and paired before.
        0 | 3 => return Ok(()),
        // A failed authentication, and a question we did not say we can answer.
        9 | 16 => return Err(PairError::NeedsPin),
        7 => return Err(PairError::TimedOut),
        1 => "The device is not ready to pair. Put it in pairing mode.".to_owned(),
        2 => "Pairing failed".to_owned(),
        4 => "The device refused the connection".to_owned(),
        _ => format!("Pairing failed (status {status})"),
    };
    Err(PairError::Refused(why))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R74
    #[test]
    fn a_pin_and_a_silence_are_told_apart_from_a_refusal() {
        assert_eq!((pairing_outcome(0), pairing_outcome(3)), (Ok(()), Ok(())));
        assert_eq!(
            (pairing_outcome(9), pairing_outcome(16)),
            (Err(PairError::NeedsPin), Err(PairError::NeedsPin))
        );
        assert_eq!(pairing_outcome(7), Err(PairError::TimedOut));
        assert_eq!(pairing_outcome(99), Err(PairError::Refused("Pairing failed (status 99)".to_owned())));
    }
}
