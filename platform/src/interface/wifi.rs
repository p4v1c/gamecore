//! Wi-Fi, and the network adapters of the PC. Spec 08 §1.11; 01 F16, §2.4, §2.8.

use std::net::{IpAddr, SocketAddr, UdpSocket};

use crate::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    /// Word for word, colons and all.
    pub ssid: String,
    /// 0 to 100.
    pub signal: u8,
    /// Empty: an open network.
    pub security: String,
    /// 0: not known.
    pub channel: u32,
    pub frequency_mhz: u32,
    /// `130 Mb/s`, empty on Windows.
    pub rate: String,
    pub is_connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    WrongPassword,
    TimedOut,
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RadioError {
    /// A switch on the PC, or its BIOS.
    Blocked,
    TimedOut,
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    Wired,
    Wifi,
    /// A VPN, a virtual switch: never the address to show.
    Virtual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub kind: AdapterKind,
    pub is_connected: bool,
    pub addresses: Vec<IpAddr>,
    pub gateway: Option<IpAddr>,
    pub dns: Vec<IpAddr>,
    pub mac: String,
    /// The network a connected Wi-Fi adapter is on.
    pub ssid: Option<String>,
}

pub trait Wifi: Send + Sync {
    /// Every access point heard, several for one network. `rescan`: search before answering, where it is quick.
    fn access_points(&self, rescan: bool) -> Result<Vec<AccessPoint>>;
    /// `None` uses the password the system kept. The password never goes on a command line.
    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError>;
    /// Removes what the system saved for this SSID.
    fn forget(&self, ssid: &str) -> Result<()>;
    fn leave(&self) -> Result<()>;
    /// `Ok(None)`: this PC has no Wi-Fi.
    fn radio(&self) -> Result<Option<bool>>;
    /// Gives the state read back.
    fn set_radio(&self, on: bool) -> std::result::Result<Option<bool>, RadioError>;
    fn adapters(&self) -> Result<Vec<Adapter>>;
    /// The address the system would send from to the internet, a VPN's included. `None`: no network. Nothing
    /// is sent, and the question is the same on both systems.
    fn route_address(&self) -> Option<IpAddr> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect(SocketAddr::from(([8, 8, 8, 8], 80))).ok()?;
        socket.local_addr().ok().map(|address| address.ip())
    }
    /// Windows: makes the joined network private. Gives its former category, `None` when nothing changed.
    fn trust_network(&self, ssid: &str) -> Result<Option<String>>;
}
