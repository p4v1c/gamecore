//! `GET /api/sysinfo`: the address, the room, the version, the pads and the BIOS files, on one page.
//! Spec 01 §2.4.

mod routes;

use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    time::Duration,
};

use platform::{Adapter, AdapterKind};
use serde_json::{Value, json};

use crate::{App, addons, bios, controllers, foundation::errors::Result};

pub use routes::routes;

const LIMIT: Duration = Duration::from_secs(10);
/// The addon that takes games from a phone.
const GAMES_ADDON: &str = "rom-manager";
/// Shown without a network.
const NO_ADDRESS: &str = "\u{2014}";

pub async fn describe(app: &App) -> Result<Value> {
    let of_worker = app.clone();
    app.workers.run("system", LIMIT, move || read(&of_worker)).await
}

fn read(app: &App) -> Result<Value> {
    let disk = platform::files::disk_space(&app.paths.roots().data)?;
    let web = if addons::is_installed(app, GAMES_ADDON) {
        // By name: the address of the PC changes.
        format!("https://{}.local:{}", app.machine.computer_name.to_lowercase(), app.config.lan_port)
    } else {
        String::new()
    };
    Ok(json!({
        "ip": address(app).map_or_else(|| NO_ADDRESS.to_owned(), |ip| ip.to_string()),
        "web": web,
        "storage_used_gb": gigabytes(disk.total.saturating_sub(disk.free)),
        "storage_total_gb": gigabytes(disk.total),
        "storage_free_gb": gigabytes(disk.free),
        "version": app.config.version,
        "controllers": controllers::batteries(app),
        "bios": bios::summary(app),
        "platform": app.machine.capabilities.system,
        "capabilities": app.machine.capabilities,
    }))
}

/// Of 1000, as disks are sold.
fn gigabytes(bytes: u64) -> f64 {
    (bytes as f64 / 1e8).round() / 10.0
}

/// The address another device of the home network reaches this PC by.
fn address(app: &App) -> Option<IpAddr> {
    let adapters = app.machine.wifi.adapters().unwrap_or_default();
    choose_address(route_address(), &adapters)
}

/// The address the system would send from. Nothing is sent.
fn route_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(SocketAddr::from(([8, 8, 8, 8], 80))).ok()?;
    socket.local_addr().ok().map(|address| address.ip())
}

/// `route`, unless it belongs to a VPN or a virtual switch.
fn choose_address(route: Option<IpAddr>, adapters: &[Adapter]) -> Option<IpAddr> {
    let route = route?;
    let physical = || adapters.iter().filter(|it| it.is_connected && it.kind != AdapterKind::Virtual);
    if physical().any(|adapter| adapter.addresses.contains(&route)) {
        return Some(route);
    }
    physical()
        .filter_map(|adapter| Some((adapter, *adapter.addresses.iter().find(|ip| ip.is_ipv4())?)))
        .min_by_key(|(adapter, _)| (adapter.kind != AdapterKind::Wired, adapter.gateway.is_none()))
        .map_or(Some(route), |(_, ip)| Some(ip))
}

#[cfg(test)]
mod tests {
    use platform::Os;

    use super::*;
    use crate::server::testing::TestServer;

    fn adapter(kind: AdapterKind, ip: &str, has_gateway: bool) -> Adapter {
        Adapter {
            name: "a".into(),
            kind,
            is_connected: true,
            addresses: vec![ip.parse().unwrap()],
            gateway: has_gateway.then(|| "192.168.1.1".parse().unwrap()),
            dns: vec![],
            mac: String::new(),
            ssid: None,
        }
    }

    // spec 01 R53
    #[test]
    fn the_address_shown_is_never_a_vpn_s() {
        let choose = |route: &str, adapters: &[Adapter]| {
            choose_address(Some(route.parse().unwrap()), adapters).unwrap().to_string()
        };
        let vpn = adapter(AdapterKind::Virtual, "10.8.0.2", true);
        let wifi = adapter(AdapterKind::Wifi, "192.168.1.30", true);
        let switch = adapter(AdapterKind::Wired, "169.254.1.1", false);
        let cable = adapter(AdapterKind::Wired, "192.168.1.20", true);
        assert_eq!(choose("192.168.1.30", &[cable.clone(), wifi.clone()]), "192.168.1.30");
        assert_eq!(choose("10.8.0.2", &[vpn.clone(), wifi, switch, cable]), "192.168.1.20");
        assert_eq!(choose("10.8.0.2", &[vpn]), "10.8.0.2");
        assert_eq!(choose_address(None, &[]), None);
    }

    // spec 01 R52
    #[tokio::test]
    async fn the_page_answers_with_nothing_plugged_in() {
        let server = TestServer::on(Os::Windows);
        server.pc().refuse("wifi", true);
        let body = server.get("/api/sysinfo").await.json();
        assert_eq!(body["version"], "v1.2.3");
        assert_eq!(body["web"], "");
        assert_eq!(body["controllers"], json!([]));
        assert_eq!(body["bios"], json!({"ok": null, "systems": {}}));
        assert_eq!(body["platform"], "windows");
        assert_eq!(body["capabilities"]["bezels"], false);
        assert!(body["storage_total_gb"].as_f64().unwrap() > 0.0);
    }
}
