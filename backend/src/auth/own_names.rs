//! Which names are this PC's. Caddy asks before it makes a certificate. Spec 01 §2.8, F6.

use std::{
    net::{IpAddr, Ipv4Addr, ToSocketAddrs, UdpSocket},
    time::Duration,
};

use crate::{
    App,
    foundation::{errors::Result, log_files::one_line},
};

/// Caddy waits ten seconds for the answer.
const LIMIT: Duration = Duration::from_secs(5);

/// Any phone can ask for any name: without this the PC would sign certificates without end.
pub async fn is_own_name(app: &App, name: &str) -> Result<bool> {
    let name = name.trim().trim_end_matches('.').to_lowercase();
    let of_worker = app.clone();
    app.workers
        .run("names", LIMIT, move || {
            let is_own = is_own(&of_worker, &name);
            if !is_own {
                log::info!("no certificate for {:?}: not a name of this PC", one_line(&name));
            }
            Ok::<_, crate::foundation::Error>(is_own)
        })
        .await
}

fn is_own(app: &App, name: &str) -> bool {
    let computer = app.machine.computer_name.to_lowercase();
    if name.is_empty() {
        return false;
    }
    if name == "localhost" || name == computer || name.strip_suffix(".local") == Some(&computer) {
        return true;
    }
    let is_ours = |address| is_own_address(app, address);
    // `%eth0` after a local IPv6 address names our own side of it.
    if let Ok(address) = name.split('%').next().unwrap_or_default().parse() {
        return is_ours(address);
    }
    // A name we do not know, but which leads here: that of a VPN, for example.
    (name, 0).to_socket_addrs().is_ok_and(|mut found| found.any(|found| is_ours(found.ip())))
}

/// Asked of the system each time: the address changes with the network. Nothing is sent.
fn is_own_address(app: &App, address: IpAddr) -> bool {
    let address = address.to_canonical();
    if address.is_unspecified() || address.is_multicast() || address == IpAddr::V4(Ipv4Addr::BROADCAST) {
        return false;
    }
    // Only an address of an adapter can be taken. That of a whole network can too, but not spoken to.
    let is_taken = || UdpSocket::bind((address, 0)).and_then(|socket| socket.connect((address, 9))).is_ok();
    app.machine.wifi.route_address() == Some(address) || is_taken()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

    // spec 01 R21
    #[test]
    fn only_the_names_of_this_pc_are_its_own() {
        let server = TestServer::start();
        for own in ["localhost", "127.0.0.1", "::1", "gamecore", "gamecore.local", "192.0.2.10"] {
            assert!(is_own(&server.app, own), "{own}");
        }
        for other in [
            "",
            "evil.invalid",
            "gamecore.evil.invalid",
            "gamecore.local.evil.invalid",
            "192.0.2.11",
            "2001:db8::1",
            "0.0.0.0",
            "::",
            "255.255.255.255",
            "224.0.0.251",
            "ff02::fb",
        ] {
            assert!(!is_own(&server.app, other), "{other}");
        }
    }
}
