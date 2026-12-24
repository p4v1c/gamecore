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
/// Apart from the rest: without Internet they hang.
const LOOKUPS: &str = "name lookups";

/// Any phone can ask for any name: without this the PC would sign certificates without end.
pub async fn is_own_name(app: &App, name: &str) -> Result<bool> {
    let name = name.trim().trim_end_matches('.').to_lowercase();
    if is_known(app, &name) {
        return Ok(true);
    }
    let family = if address_in(&name).is_some() { "addresses" } else { LOOKUPS };
    let of_worker = app.clone();
    app.workers
        .run(family, LIMIT, move || {
            let is_own = leads_here(&of_worker, &name);
            if !is_own {
                log::info!("no certificate for {:?}: not a name of this PC", one_line(&name));
            }
            Ok::<_, crate::foundation::Error>(is_own)
        })
        .await
}

/// Without a question to anybody.
fn is_known(app: &App, name: &str) -> bool {
    let computer = app.machine.computer_name.to_lowercase();
    !name.is_empty()
        && (name == "localhost" || name == computer || name.strip_suffix(".local") == Some(&computer))
}

/// `%eth0` after a local IPv6 address names our own side of it.
fn address_in(name: &str) -> Option<IpAddr> {
    name.split('%').next()?.parse().ok()
}

fn leads_here(app: &App, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let is_ours = |address| is_own_address(app, address);
    if let Some(address) = address_in(name) {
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
    // Linux lets a program take any of 127.0.0.0/8: millions of names, for whoever asks.
    if address.is_loopback() {
        return address == IpAddr::V4(Ipv4Addr::LOCALHOST) || address.is_ipv6();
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
    #[tokio::test]
    async fn only_the_names_of_this_pc_are_its_own() {
        let server = TestServer::start();
        for own in ["localhost", "127.0.0.1", "::1", "gamecore", "gamecore.local", "192.0.2.10"] {
            assert!(is_own_name(&server.app, own).await.unwrap(), "{own}");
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
            "127.9.9.9",
            "::ffff:127.4.4.4",
            "0x7f.9.9.9",
        ] {
            assert!(!is_own_name(&server.app, other).await.unwrap(), "{other}");
        }
    }

    #[tokio::test]
    async fn lookups_that_hang_do_not_hold_back_the_addresses_of_this_pc() {
        let server = TestServer::start();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let wait = std::sync::Arc::new(std::sync::Mutex::new(wait));
        let hanging = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        // On a busy PC the limit may pass before the work begins: it is given up, and asked again.
        while hanging.load(std::sync::atomic::Ordering::SeqCst) < 3 {
            let (wait, begun) = (wait.clone(), hanging.clone());
            let hang = move || {
                begun.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = wait.lock().map(|wait| wait.recv());
                Ok::<_, crate::foundation::Error>(())
            };
            assert!(server.app.workers.run(LOOKUPS, Duration::from_millis(20), hang).await.is_err());
        }
        for own in ["gamecore.local", "192.0.2.10", "127.0.0.1"] {
            assert!(is_own_name(&server.app, own).await.unwrap(), "{own}");
        }
        assert!(is_own_name(&server.app, "tv.example").await.is_err());
        drop(release);
    }
}
