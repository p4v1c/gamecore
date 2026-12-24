//! Windows: bluetooth. Not written yet: every answer is "unavailable".

use std::time::Duration;

use crate::{Bluetooth, BluetoothDevice, Error, Mac, PairError, Result};

#[derive(Default)]
pub struct WindowsBluetooth;

impl Bluetooth for WindowsBluetooth {
    fn paired(&self) -> Result<Vec<BluetoothDevice>> {
        Err(Error::Unavailable)
    }

    fn scan(&self, _time: Duration) -> Result<Vec<BluetoothDevice>> {
        Err(Error::Unavailable)
    }

    fn pair(&self, _address: &Mac) -> std::result::Result<bool, PairError> {
        Err(PairError::Refused(Error::Unavailable.to_string()))
    }

    fn connect(&self, _address: &Mac) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn disconnect(&self, _address: &Mac) -> Result<bool> {
        Err(Error::Unavailable)
    }

    fn forget(&self, _address: &Mac) -> Result<()> {
        Err(Error::Unavailable)
    }
}
