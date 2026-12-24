//! Bluetooth devices of the settings page. Spec 08 §1.10.

use std::{fmt, str::FromStr, time::Duration};

use crate::{Error, Result};

/// A Bluetooth address, upper case. Parsed at the edge: nothing else ever reaches the system.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mac(String);

impl Mac {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Mac {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let is_pair = |pair: &str| pair.len() == 2 && pair.bytes().all(|b| b.is_ascii_hexdigit());
        if text.split(':').count() == 6 && text.split(':').all(is_pair) {
            Ok(Self(text.to_ascii_uppercase()))
        } else {
            Err(Error::other("not a Bluetooth address"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub address: Mac,
    /// Empty when it gives none.
    pub name: String,
    pub is_connected: bool,
    pub is_paired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// The device wants a PIN typed: the box cannot.
    NeedsPin,
    TimedOut,
    Refused(String),
}

pub trait Bluetooth: Send + Sync {
    fn paired(&self) -> Result<Vec<BluetoothDevice>>;
    /// Searches for `time`, then gives only what is not paired. `Unavailable`: this PC has no adapter.
    fn scan(&self, time: Duration) -> Result<Vec<BluetoothDevice>>;
    /// Pairs, trusts, connects. `Ok(false)`: paired, not connected yet.
    fn pair(&self, address: &Mac) -> std::result::Result<bool, PairError>;
    /// `Unavailable` on Windows, which connects by itself.
    fn connect(&self, address: &Mac) -> Result<()>;
    /// `Ok(false)`: the system keeps the link.
    fn disconnect(&self, address: &Mac) -> Result<bool>;
    /// The caller reads `paired` again: that list is the proof.
    fn forget(&self, address: &Mac) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::Mac;

    // spec 08 R73, R72
    #[test]
    fn only_an_address_is_an_address() {
        assert_eq!("aa:bb:cc:dd:ee:0f".parse::<Mac>().unwrap().as_str(), "AA:BB:CC:DD:EE:0F");
        for text in
            ["", "AA:BB:CC:DD:EE", "AA:BB:CC:DD:EE:FF\n", "AA:BB:CC:DD:EE:FG", "--help", "AABBCCDDEEFF"]
        {
            assert!(text.parse::<Mac>().is_err(), "{text:?}");
        }
    }
}
