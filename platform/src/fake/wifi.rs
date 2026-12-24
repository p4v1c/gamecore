//! A wired PC that also hears two networks. The password of `Living room` is `password`.

use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
};

use super::controls::{Controls, lock};
use crate::{AccessPoint, Adapter, AdapterKind, JoinError, RadioError, Result, Wifi};

const GATEWAY: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const OWN_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

struct State {
    is_radio_on: bool,
    joined: Option<String>,
}

pub struct FakeWifi {
    controls: Arc<Controls>,
    state: Mutex<State>,
}

impl FakeWifi {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone(), state: Mutex::new(State { is_radio_on: true, joined: None }) }
    }
}

impl Wifi for FakeWifi {
    fn access_points(&self, _rescan: bool) -> Result<Vec<AccessPoint>> {
        self.controls.check("wifi")?;
        let state = lock(&self.state);
        if !state.is_radio_on {
            return Ok(Vec::new());
        }
        let point = |(ssid, signal, security, channel, frequency_mhz): (&str, u8, &str, u32, u32)| {
            let is_connected = state.joined.as_deref() == Some(ssid);
            AccessPoint {
                ssid: ssid.to_owned(),
                signal,
                security: security.to_owned(),
                channel,
                frequency_mhz,
                rate: "130 Mb/s".to_owned(),
                is_connected,
            }
        };
        Ok([("Living room", 82, "WPA2", 36, 5180), ("Hotel: free", 40, "", 6, 2437)].map(point).to_vec())
    }

    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError> {
        self.controls
            .act("wifi", format!("join {ssid}"))
            .map_err(|error| JoinError::Refused(error.to_string()))?;
        if ssid == "Living room" && password.is_some_and(|password| password != "password") {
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
        let adapter = |name: &str, kind, is_connected: bool, last: u8, ssid| Adapter {
            name: name.to_owned(),
            kind,
            is_connected,
            addresses: if is_connected { vec![Ipv4Addr::new(192, 0, 2, last).into()] } else { Vec::new() },
            gateway: is_connected.then_some(GATEWAY),
            dns: if is_connected { vec![GATEWAY] } else { Vec::new() },
            mac: format!("02:00:00:00:01:{last:02X}"),
            ssid,
        };
        Ok(vec![
            adapter("eth0", AdapterKind::Wired, true, 10, None),
            adapter("wlan0", AdapterKind::Wifi, ssid.is_some(), 11, ssid),
        ])
    }

    fn route_address(&self) -> Option<IpAddr> {
        Some(OWN_ADDRESS)
    }

    fn trust_network(&self, ssid: &str) -> Result<Option<String>> {
        self.controls.act("wifi", format!("trust {ssid}"))?;
        Ok(None)
    }
}
