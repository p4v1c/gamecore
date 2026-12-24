//! Linux: NetworkManager, asked through `nmcli`.

mod join;
mod read;

use std::{path::Path, thread, time::Duration};

use super::session;
use crate::{AccessPoint, Adapter, AdapterKind, Error, JoinError, RadioError, Result, Wifi, ask};

/// It answers from what NetworkManager knows: slower means that it hangs.
const LIMIT: Duration = Duration::from_secs(10);
/// `dev wifi` searches by itself when what it knows is old.
const SEARCH: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct LinuxWifi;

impl Wifi for LinuxWifi {
    /// The present list at once; a new search runs beside, for the next time.
    fn access_points(&self, rescan: bool) -> Result<Vec<AccessPoint>> {
        if rescan {
            // Refused when the last search is a few seconds old: nothing to say.
            thread::spawn(|| nmcli(&["dev", "wifi", "rescan"], SEARCH));
        }
        let fields = "SSID,SIGNAL,SECURITY,ACTIVE,CHAN,FREQ,RATE";
        Ok(read::access_points(&nmcli(&["-t", "-f", fields, "dev", "wifi"], SEARCH)?))
    }

    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError> {
        join::join(|| session::command("nmcli"), ssid, password)
    }

    /// By the SSID and not by the name of the profile: `nmcli` calls its second one `<SSID> 1`.
    fn forget(&self, ssid: &str) -> Result<()> {
        let saved = nmcli(&["-t", "-f", "UUID,TYPE", "con", "show"], LIMIT)?;
        let ids = read::wifi_profiles(&saved);
        if ids.is_empty() {
            return Ok(());
        }
        let mut question = vec!["-t", "-f", "connection.uuid,802-11-wireless.ssid", "con", "show"];
        question.extend(ids.iter().map(String::as_str));
        // One that stays does not save the others.
        let mut outcome = Ok(());
        for id in read::profiles_of(&nmcli(&question, LIMIT)?, ssid) {
            outcome = nmcli(&["con", "delete", "uuid", &id], LIMIT).map(|_| ()).and(outcome);
        }
        outcome
    }

    fn leave(&self) -> Result<()> {
        let devices = read::devices(&nmcli(&DEVICES, LIMIT)?);
        let mut radios = devices.iter().filter(|device| device.kind == "wifi");
        let radio = radios.clone().find(|device| device.is_connected).or_else(|| radios.next());
        let name = &radio.ok_or(Error::Unavailable)?.name;
        nmcli(&["dev", "disconnect", name], LIMIT).map(|_| ())
    }

    fn radio(&self) -> Result<Option<bool>> {
        Ok(read::radio(&nmcli(&["-t", "-f", "WIFI-HW,WIFI", "radio"], LIMIT)?))
    }

    fn set_radio(&self, on: bool) -> std::result::Result<Option<bool>, RadioError> {
        let refused = |error| match error {
            Error::TimedOut => RadioError::TimedOut,
            error => RadioError::Refused(error.to_string()),
        };
        nmcli(&["radio", "wifi", if on { "on" } else { "off" }], LIMIT).map_err(refused)?;
        let now = self.radio().map_err(refused)?;
        // "on" is accepted under a switch that is off, and changes nothing.
        if on && now == Some(false) { Err(RadioError::Blocked) } else { Ok(now) }
    }

    fn adapters(&self) -> Result<Vec<Adapter>> {
        let devices = read::devices(&nmcli(&DEVICES, LIMIT)?);
        let known = devices.into_iter().filter(|device| ["wifi", "ethernet"].contains(&device.kind.as_str()));
        known.map(|device| adapter(&device)).collect()
    }

    fn trust_network(&self, _ssid: &str) -> Result<Option<String>> {
        Ok(None)
    }
}

const DEVICES: [&str; 5] = ["-t", "-f", "DEVICE,TYPE,STATE,CON-UUID", "dev", "status"];

fn adapter(device: &read::Device) -> Result<Adapter> {
    // Those of virtual machines are "ethernet" too, but nothing carries them.
    let is_real = Path::new("/sys/class/net").join(&device.name).join("device").exists();
    let kind = match device.kind.as_str() {
        "wifi" => AdapterKind::Wifi,
        _ if is_real => AdapterKind::Wired,
        _ => AdapterKind::Virtual,
    };
    let mut ssid = None;
    if kind == AdapterKind::Wifi && device.is_connected {
        // The name of the profile can be another word than the SSID.
        let question = ["-t", "-f", "802-11-wireless.ssid", "con", "show", &device.profile];
        ssid = read::values(&nmcli(&question, LIMIT)?, "802-11-wireless.ssid").next();
    }
    let fields = "GENERAL.HWADDR,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS";
    let about = nmcli(&["-t", "-f", fields, "dev", "show", &device.name], LIMIT)?;
    Ok(read::adapter(device, kind, ssid, &about))
}

fn nmcli(args: &[&str], limit: Duration) -> Result<String> {
    let answer = ask(session::command("nmcli").args(args), limit)?;
    if answer.is_success() { Ok(answer.stdout) } else { Err(Error::other(answer.complaint())) }
}
