//! A connected pad, a paired headset that sleeps, and two more devices in the room. `POST /api/dev/bluetooth-pin`
//! makes the next pairing want a PIN, `POST /api/dev/bluetooth-awake` lets every device be connected.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::controls::{Controls, lock};
use crate::{Bluetooth, BluetoothDevice, Error, Mac, Os, PairError, Result};

pub struct FakeBluetooth {
    controls: Arc<Controls>,
    devices: Mutex<Vec<BluetoothDevice>>,
    wants_pin: Arc<AtomicBool>,
    is_awake: Arc<AtomicBool>,
}

impl FakeBluetooth {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let device = |address: &str, name: &str, is_connected, is_paired| {
            let name = name.to_owned();
            address.parse().ok().map(|address| BluetoothDevice { address, name, is_connected, is_paired })
        };
        let devices = [
            device("02:00:00:00:00:01", "DualSense Wireless Controller", true, true),
            device("02:00:00:00:00:02", "Invented Headset", false, true),
            device("02:00:00:00:00:03", "Invented Speaker", false, false),
            device("02:00:00:00:00:04", "02-00-00-00-00-04", false, false),
        ];
        let wants_pin = Arc::new(AtomicBool::new(false));
        let asked = wants_pin.clone();
        controls.on("bluetooth-pin", serde_json::Value::Null, move |_| {
            asked.store(true, Ordering::SeqCst);
            Ok(())
        });
        let is_awake = Arc::new(AtomicBool::new(false));
        let awake = is_awake.clone();
        controls.on("bluetooth-awake", serde_json::json!({"awake": true}), move |body| {
            awake.store(body["awake"] != false, Ordering::SeqCst);
            Ok(())
        });
        Self {
            controls: controls.clone(),
            devices: Mutex::new(devices.into_iter().flatten().collect()),
            wants_pin,
            is_awake,
        }
    }

    fn change(&self, address: &Mac, change: impl Fn(&mut BluetoothDevice)) {
        lock(&self.devices).iter_mut().filter(|device| device.address == *address).for_each(change);
    }

    fn listed(&self, is_paired: bool) -> Vec<BluetoothDevice> {
        lock(&self.devices).iter().filter(|device| device.is_paired == is_paired).cloned().collect()
    }
}

impl Bluetooth for FakeBluetooth {
    fn paired(&self) -> Result<Vec<BluetoothDevice>> {
        self.controls.check("bluetooth")?;
        Ok(self.listed(true))
    }

    /// Does not wait: nobody wants a test of ten seconds.
    fn scan(&self, _time: Duration) -> Result<Vec<BluetoothDevice>> {
        self.controls.act("bluetooth", "scan")?;
        Ok(self.listed(false))
    }

    fn pair(&self, address: &Mac) -> std::result::Result<bool, PairError> {
        self.controls
            .act("bluetooth", format!("pair {address}"))
            .map_err(|error| PairError::Refused(error.to_string()))?;
        if self.wants_pin.swap(false, Ordering::SeqCst) {
            return Err(PairError::NeedsPin);
        }
        let is_awake = self.is_awake.load(Ordering::SeqCst);
        self.change(address, |device| (device.is_paired, device.is_connected) = (true, is_awake));
        Ok(is_awake)
    }

    fn connect(&self, address: &Mac) -> Result<()> {
        if self.controls.system == Os::Windows {
            return Err(Error::Unavailable);
        }
        self.controls.act("bluetooth", format!("connect {address}"))?;
        let is_connected = |device: &BluetoothDevice| device.address == *address && device.is_connected;
        if !self.is_awake.load(Ordering::SeqCst) && !lock(&self.devices).iter().any(is_connected) {
            return Err(Error::other("org.bluez.Error.Failed br-connection-page-timeout"));
        }
        self.change(address, |device| device.is_connected = true);
        Ok(())
    }

    fn disconnect(&self, address: &Mac) -> Result<bool> {
        self.controls.act("bluetooth", format!("disconnect {address}"))?;
        self.change(address, |device| device.is_connected = false);
        Ok(true)
    }

    fn forget(&self, address: &Mac) -> Result<()> {
        self.controls.act("bluetooth", format!("forget {address}"))?;
        self.change(address, |device| (device.is_paired, device.is_connected) = (false, false));
        Ok(())
    }
}
