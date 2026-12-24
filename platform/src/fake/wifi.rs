//! A PC on `Invented Home` by Wi-Fi, with a cable that is not plugged in. The password of every network is
//! `right-password`. `POST /api/dev/internet {"status": 204}` is what the probe answers; without it, nothing.

use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
};

use super::controls::{Controls, lock};
use crate::{AccessPoint, Adapter, AdapterKind, Error, JoinError, Os, ProbeAnswer, RadioError, Result, Wifi};

const GATEWAY: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const OWN_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
const OTHER_DNS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 53));

const PASSWORD: &str = "right-password";
/// SSID, signal, security, channel, MHz, Mb/s.
const HEARD: [(&str, u8, &str, u32, u32, u32); 4] = [
    ("Invented Home", 82, "WPA2", 36, 5180, 540),
    ("Invented Home", 61, "WPA2", 6, 2437, 130),
    ("Cafe: Free", 47, "", 1, 2412, 65),
    ("Neighbour", 23, "WPA3", 1, 5955, 1200),
];

struct State {
    is_radio_on: bool,
    joined: Option<String>,
}

pub struct FakeWifi {
    controls: Arc<Controls>,
    state: Mutex<State>,
    internet: Arc<Mutex<Option<ProbeAnswer>>>,
}

impl FakeWifi {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let internet = Arc::<Mutex<Option<ProbeAnswer>>>::default();
        let answer = internet.clone();
        let example = serde_json::json!({"status": 302, "location": "http://192.0.2.1/login"});
        controls.on("internet", example, move |body| {
            let location = body["location"].as_str().map(str::to_owned);
            let status = body["status"].as_u64().and_then(|status| status.try_into().ok());
            *lock(&answer) = status.map(|status| ProbeAnswer { status, location });
            Ok(())
        });
        let state = State { is_radio_on: true, joined: Some("Invented Home".to_owned()) };
        Self { controls: controls.clone(), state: Mutex::new(state), internet }
    }
}

impl Wifi for FakeWifi {
    fn access_points(&self, _rescan: bool) -> Result<Vec<AccessPoint>> {
        self.controls.check("wifi")?;
        let state = lock(&self.state);
        if !state.is_radio_on {
            return Ok(Vec::new());
        }
        let mut points = HEARD.map(|(ssid, signal, security, channel, frequency_mhz, rate)| AccessPoint {
            ssid: ssid.to_owned(),
            signal,
            security: security.to_owned(),
            channel,
            frequency_mhz,
            rate: if self.controls.system == Os::Linux { format!("{rate} Mb/s") } else { String::new() },
            is_connected: false,
        });
        // One access point of the network, not all of them.
        if let Some(point) = points.iter_mut().find(|point| state.joined.as_ref() == Some(&point.ssid)) {
            point.is_connected = true;
        }
        Ok(points.to_vec())
    }

    fn can_join(&self, ssid: &str) -> std::result::Result<(), JoinError> {
        if self.controls.system == Os::Linux && ssid.starts_with('-') {
            return Err(JoinError::Refused("SSIDs starting with '-' are not supported".to_owned()));
        }
        Ok(())
    }

    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError> {
        self.controls
            .act("wifi", format!("join {ssid}"))
            .map_err(|error| JoinError::Refused(error.to_string()))?;
        let Some((.., security, _, _, _)) = HEARD.iter().find(|(heard, ..)| *heard == ssid) else {
            return Err(JoinError::Refused(match self.controls.system {
                Os::Linux => format!("Error: No network with SSID '{ssid}' found."),
                Os::Windows => "Network not found".to_owned(),
            }));
        };
        if !security.is_empty() && password.is_some_and(|password| password != PASSWORD) {
            return Err(JoinError::WrongPassword);
        }
        lock(&self.state).joined = Some(ssid.to_owned());
        Ok(())
    }

    fn forget(&self, ssid: &str) -> Result<()> {
        self.controls.act("wifi", format!("forget {ssid}"))
    }

    fn leave(&self) -> Result<()> {
        self.controls.act("wifi", "leave")?;
        lock(&self.state).joined = None;
        Ok(())
    }

    fn radio(&self) -> Result<Option<bool>> {
        self.controls.check("wifi")?;
        Ok(Some(lock(&self.state).is_radio_on))
    }

    fn set_radio(&self, on: bool) -> std::result::Result<Option<bool>, RadioError> {
        self.controls.act("wifi", format!("radio {on}")).map_err(|_| RadioError::Blocked)?;
        lock(&self.state).is_radio_on = on;
        Ok(Some(on))
    }

    fn adapters(&self) -> Result<Vec<Adapter>> {
        self.controls.check("wifi")?;
        let ssid = lock(&self.state).joined.clone();
        let is_joined = ssid.is_some();
        let wifi = Adapter {
            name: "wlan0".to_owned(),
            kind: AdapterKind::Wifi,
            is_connected: is_joined,
            addresses: if is_joined { vec![OWN_ADDRESS] } else { Vec::new() },
            gateway: is_joined.then_some(GATEWAY),
            dns: if is_joined { vec![GATEWAY, OTHER_DNS] } else { Vec::new() },
            mac: "02:00:00:00:00:10".to_owned(),
            ssid,
        };
        let cable = Adapter {
            name: "eth0".to_owned(),
            kind: AdapterKind::Wired,
            is_connected: false,
            addresses: Vec::new(),
            gateway: None,
            dns: Vec::new(),
            mac: "02:00:00:00:00:11".to_owned(),
            ssid: None,
        };
        Ok(vec![wifi, cable])
    }

    fn route_address(&self) -> Option<IpAddr> {
        Some(OWN_ADDRESS)
    }

    fn probe_internet(&self) -> Result<ProbeAnswer> {
        lock(&self.internet).clone().ok_or(Error::Unavailable)
    }

    fn scan_asks_first(&self) -> bool {
        self.controls.system == Os::Windows
    }

    fn trust_network(&self, ssid: &str) -> Result<Option<String>> {
        self.controls.act("wifi", format!("trust {ssid}"))?;
        Ok((self.controls.system == Os::Windows).then(|| ssid.to_owned()))
    }
}
