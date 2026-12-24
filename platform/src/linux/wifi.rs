//! Linux: NetworkManager, asked through `nmcli`.

mod join;
mod read;

use std::{path::Path, process::Command, thread, time::Duration};

use super::session;
use crate::{AccessPoint, Adapter, AdapterKind, Error, JoinError, RadioError, Result, Wifi, ask};

/// It answers from what NetworkManager knows: slower means that it hangs.
const LIMIT: Duration = Duration::from_secs(10);
/// `dev wifi` searches by itself when what it knows is old.
const SEARCH: Duration = Duration::from_secs(20);

pub struct LinuxWifi {
    /// `nmcli` in the session of the player. The tests give an invented one.
    program: fn() -> Command,
}

impl Default for LinuxWifi {
    fn default() -> Self {
        Self { program: || session::command("nmcli") }
    }
}

impl Wifi for LinuxWifi {
    /// The present list at once; a new search runs beside, for the next time.
    fn access_points(&self, rescan: bool) -> Result<Vec<AccessPoint>> {
        if rescan {
            // Refused when the last search is a few seconds old: nothing to say.
            let mut search = (self.program)();
            search.args(["dev", "wifi", "rescan"]);
            thread::spawn(move || ask(&mut search, SEARCH));
        }
        let fields = "SSID,SIGNAL,SECURITY,ACTIVE,CHAN,FREQ,RATE";
        Ok(read::access_points(&self.nmcli(&["-t", "-f", fields, "dev", "wifi"], SEARCH)?))
    }

    fn can_join(&self, ssid: &str) -> std::result::Result<(), JoinError> {
        join::check(ssid)
    }

    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError> {
        join::join(self.program, ssid, password)
    }

    /// By the SSID and not by the name of the profile: `nmcli` calls its second one `<SSID> 1`.
    fn forget(&self, ssid: &str) -> Result<()> {
        let saved = self.nmcli(&["-t", "-f", "UUID,TYPE", "con", "show"], LIMIT)?;
        let ids = read::wifi_profiles(&saved);
        if ids.is_empty() {
            return Ok(());
        }
        let mut question = vec!["-t", "-f", "connection.uuid,802-11-wireless.ssid", "con", "show"];
        question.extend(ids.iter().map(String::as_str));
        // One that stays does not save the others.
        let mut outcome = Ok(());
        for id in read::profiles_of(&self.nmcli(&question, LIMIT)?, ssid) {
            outcome = self.nmcli(&["con", "delete", "uuid", &id], LIMIT).map(|_| ()).and(outcome);
        }
        outcome
    }

    fn leave(&self) -> Result<()> {
        let devices = read::devices(&self.nmcli(&DEVICES, LIMIT)?);
        let mut radios = devices.iter().filter(|device| device.kind == "wifi");
        let radio = radios.clone().find(|device| device.is_connected).or_else(|| radios.next());
        let name = &radio.ok_or(Error::Unavailable)?.name;
        self.nmcli(&["dev", "disconnect", name], LIMIT).map(|_| ())
    }

    fn radio(&self) -> Result<Option<bool>> {
        Ok(read::radio(&self.nmcli(&["-t", "-f", "WIFI-HW,WIFI", "radio"], LIMIT)?))
    }

    fn set_radio(&self, on: bool) -> std::result::Result<Option<bool>, RadioError> {
        let refused = |error| match error {
            Error::TimedOut => RadioError::TimedOut,
            error => RadioError::Refused(error.to_string()),
        };
        self.nmcli(&["radio", "wifi", if on { "on" } else { "off" }], LIMIT).map_err(refused)?;
        let now = self.radio().map_err(refused)?;
        // "on" is accepted under a switch that is off, and changes nothing.
        if on && now == Some(false) { Err(RadioError::Blocked) } else { Ok(now) }
    }

    fn adapters(&self) -> Result<Vec<Adapter>> {
        let devices = read::devices(&self.nmcli(&DEVICES, LIMIT)?);
        let known = devices.into_iter().filter(|device| ["wifi", "ethernet"].contains(&device.kind.as_str()));
        Ok(known
            .filter_map(|device| match self.adapter(&device) {
                Ok(adapter) => Some(adapter),
                // The interface of a container goes away at any moment, and does not take the others with it.
                Err(error) => {
                    log::warn!("the adapter {} cannot be read: {error}", device.name);
                    None
                }
            })
            .collect())
    }

    fn trust_network(&self, _ssid: &str) -> Result<Option<String>> {
        Ok(None)
    }
}

const DEVICES: [&str; 5] = ["-t", "-f", "DEVICE,TYPE,STATE,CON-UUID", "dev", "status"];

impl LinuxWifi {
    fn adapter(&self, device: &read::Device) -> Result<Adapter> {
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
            let answer = self.nmcli(&question, LIMIT).unwrap_or_default();
            ssid = read::values(&answer, "802-11-wireless.ssid").next();
        }
        let fields = "GENERAL.HWADDR,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS";
        let about = self.nmcli(&["-t", "-f", fields, "dev", "show", &device.name], LIMIT)?;
        Ok(read::adapter(device, kind, ssid, &about))
    }

    fn nmcli(&self, args: &[&str], limit: Duration) -> Result<String> {
        let answer = ask((self.program)().args(args), limit)?;
        if answer.is_success() { Ok(answer.stdout) } else { Err(Error::other(answer.complaint())) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PC whose container went away between two questions, on a network saved under another name.
    const INVENTED: &str = r#"case "$*" in
        *"dev status") printf 'veth9:ethernet:connected:a-1\nwlan0:wifi:connected:b-2\n';;
        *"dev show wlan0") printf 'GENERAL.HWADDR:02:00:00:00:00:10\nIP4.ADDRESS[1]:192.0.2.10/24\n';;
        *"UUID,TYPE con show") printf 'b-2:802-11-wireless\n';;
        *"ssid con show b-2") printf 'connection.uuid:b-2\n802-11-wireless.ssid:Back\\slash: 1\n';;
        *) echo "refused: $*" >&2; exit 10;;
    esac"#;

    fn invented() -> LinuxWifi {
        let program = || {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", INVENTED, "nmcli"]);
            command
        };
        LinuxWifi { program }
    }

    // spec 08 R80
    #[test]
    fn an_adapter_that_went_away_does_not_hide_the_others() {
        let adapters = invented().adapters().unwrap();
        assert_eq!(adapters.len(), 1);
        assert_eq!((adapters[0].name.as_str(), adapters[0].mac.as_str()), ("wlan0", "02:00:00:00:00:10"));
        assert_eq!(adapters[0].ssid.as_deref(), Some(r"Back\slash: 1"), "the network and not its profile");
    }

    // spec 08 R77, R78
    #[test]
    fn the_saved_password_of_an_ssid_with_a_backslash_is_found() {
        let asked = invented().forget(r"Back\slash: 1");
        assert_eq!(asked, Err(Error::other("refused: con delete uuid b-2")));
        assert_eq!(invented().forget("Backslash: 1"), Ok(()));
    }
}
