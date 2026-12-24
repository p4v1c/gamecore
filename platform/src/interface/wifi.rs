//! Wi-Fi, and the network adapters of the PC. Spec 08 §1.11; 01 F16, §2.4, §2.8.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

use crate::{Error, Result};

/// Answers 204 and nothing else, by plain HTTP: what a sign-in page can put itself in front of.
pub const PROBE_HOST: &str = "connectivitycheck.gstatic.com";
pub const PROBE_PATH: &str = "/generate_204";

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

/// What the page of `PROBE_HOST` answered, or somebody in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeAnswer {
    pub status: u16,
    pub location: Option<String>,
}

pub trait Wifi: Send + Sync {
    /// Every access point heard, several for one network. `rescan`: search before answering, where it is quick.
    fn access_points(&self, rescan: bool) -> Result<Vec<AccessPoint>>;
    /// Whether this system can be asked for that SSID at all: nothing saved is touched for one it cannot.
    fn can_join(&self, _ssid: &str) -> std::result::Result<(), JoinError> {
        Ok(())
    }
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
    /// One request to `PROBE_HOST`, without following a redirection. The same on both systems. 11 s at most,
    /// after the name is resolved.
    fn probe_internet(&self) -> Result<ProbeAnswer> {
        let limit = Duration::from_secs(3);
        let mut stream = connect_to_one_of((PROBE_HOST, 80).to_socket_addrs()?)?;
        stream.set_read_timeout(Some(limit))?;
        stream.set_write_timeout(Some(limit))?;
        write!(stream, "GET {PROBE_PATH} HTTP/1.1\r\nHost: {PROBE_HOST}\r\nConnection: close\r\n\r\n")?;
        read_probe(stream)
    }
    /// Windows from 11 24H2 on shows its question about the location the first time a program searches.
    fn scan_asks_first(&self) -> bool {
        false
    }
    /// Windows: makes the joined network private when it is public. Gives the name Windows has for it, `None`
    /// when nothing changed.
    fn trust_network(&self, ssid: &str) -> Result<Option<String>>;
}

/// A hotel often announces an IPv6 that leads nowhere: the other addresses are tried too.
fn connect_to_one_of(addresses: impl IntoIterator<Item = SocketAddr>) -> Result<TcpStream> {
    // Time for the second question of TCP, which comes after 1 s.
    const EACH: Duration = Duration::from_millis(2500);
    let end = Instant::now() + Duration::from_secs(5);
    let mut outcome = Err(Error::Unavailable);
    for address in addresses {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        outcome = TcpStream::connect_timeout(&address, left.min(EACH)).map_err(Error::from);
        if outcome.is_ok() {
            break;
        }
    }
    outcome
}

/// The head of an answer; what comes after it does not matter.
fn read_probe(stream: impl Read) -> Result<ProbeAnswer> {
    const LONGEST: u64 = 16 * 1024;
    let mut lines = BufReader::new(stream.take(LONGEST)).lines();
    let first = lines.next().ok_or(Error::Unavailable)??;
    let status = first.split(' ').nth(1).and_then(|word| word.parse().ok());
    let status = status.ok_or_else(|| Error::other("the answer is not HTTP"))?;
    let mut location = None;
    for line in lines {
        let line = line?;
        match line.split_once(':') {
            Some((name, value)) if name.eq_ignore_ascii_case("location") => {
                location = Some(value.trim().to_owned());
            }
            _ if line.is_empty() => break,
            _ => {}
        }
    }
    Ok(ProbeAnswer { status, location })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    // spec 08 R82
    #[test]
    fn an_address_that_leads_nowhere_leaves_its_place_to_the_next() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let open = TcpListener::bind("127.0.0.1:0").unwrap();
        let wanted = open.local_addr().unwrap();
        let stream = connect_to_one_of([closed, wanted]).unwrap();
        assert_eq!(stream.peer_addr().unwrap(), wanted);
        assert!(connect_to_one_of([closed]).is_err() && connect_to_one_of([]).is_err());
    }

    // spec 08 R82
    #[test]
    fn the_answer_of_the_probe_is_read_from_its_head() {
        let read = |text: &str| read_probe(text.as_bytes()).map(|it| (it.status, it.location));
        assert_eq!(read("HTTP/1.1 204 No Content\r\n\r\n"), Ok((204, None)));
        let hotel =
            "HTTP/1.0 302 Found\r\nServer: x\r\nlocation:  http://10.0.0.1/login?a=b:c \r\n\r\nLocation: no";
        assert_eq!(read(hotel), Ok((302, Some("http://10.0.0.1/login?a=b:c".to_owned()))));
        assert!(read("").is_err() && read("SSH-2.0-x\r\n").is_err());
    }
}
