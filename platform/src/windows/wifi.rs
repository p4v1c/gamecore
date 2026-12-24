//! Windows: Wi-Fi through WinRT, whose answers are values: those of `netsh` are sentences in the language of
//! the PC. The adapter is the first one, a console has one.

mod adapters;
mod home_network;

use std::{
    thread,
    time::{Duration, Instant},
};

use windows::{
    Devices::{
        Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
        WiFi::{WiFiAccessStatus, WiFiAdapter, WiFiAvailableNetwork, WiFiReconnectionKind},
    },
    Foundation::{AsyncStatus, IAsyncOperation},
    Security::Credentials::PasswordCredential,
    Win32::{
        Foundation::{ERROR_NOT_FOUND, ERROR_SUCCESS, HANDLE},
        NetworkManagement::WiFi::{WlanCloseHandle, WlanDeleteProfile, WlanOpenHandle},
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::{HSTRING, PCWSTR, RuntimeType, w},
};

use super::com;
use crate::{AccessPoint, Adapter, Error, JoinError, RadioError, Result, Wifi};

/// A 5 GHz network that is busy, and then its address, take more than 30 s.
const JOIN: Duration = Duration::from_secs(45);

#[derive(Default)]
pub struct WindowsWifi;

impl Wifi for WindowsWifi {
    fn access_points(&self, rescan: bool) -> Result<Vec<AccessPoint>> {
        com::ensure();
        if WiFiAdapter::RequestAccessAsync().and_then(|asked| asked.join()).map_err(words)?
            != WiFiAccessStatus::Allowed
        {
            // The privacy settings of Windows, page "Location".
            return Err(Error::Denied);
        }
        let Some(adapter) = first_adapter()? else { return Ok(Vec::new()) };
        if rescan {
            adapter.ScanAsync().and_then(|asked| asked.join()).map_err(words)?;
        }
        let joined = joined(&adapter);
        let networks = heard(&adapter).map_err(words)?;
        // One that cannot be read must not hide the others.
        let points = networks.iter().filter_map(|network| read(network, &joined).ok());
        Ok(points.filter(|point| !point.ssid.is_empty()).collect())
    }

    fn join(&self, ssid: &str, password: Option<&str>) -> std::result::Result<(), JoinError> {
        com::ensure();
        let refused = |why: &str| JoinError::Refused(why.to_owned());
        let failed = |error| JoinError::Refused(words(error).to_string());
        let adapter = first_adapter().map_err(|error| refused(&error.to_string()))?;
        let adapter = adapter.ok_or_else(|| refused("No Wi-Fi adapter"))?;
        adapter.ScanAsync().and_then(|asked| asked.join()).map_err(failed)?;
        let signal = |network: &WiFiAvailableNetwork| {
            network.NetworkRssiInDecibelMilliwatts().unwrap_or(f64::NEG_INFINITY)
        };
        let network = heard(&adapter)
            .map_err(failed)?
            .into_iter()
            .filter(|network| network.Ssid().is_ok_and(|name| name == ssid))
            .max_by(|a, b| signal(a).total_cmp(&signal(b)))
            .ok_or_else(|| refused("The network is out of range"))?;
        let automatic = WiFiReconnectionKind::Automatic;
        let connect = || {
            let asked = match password {
                None => adapter.ConnectAsync(&network, automatic)?,
                Some(password) => {
                    let credential = PasswordCredential::new()?;
                    credential.SetPassword(&password.into())?;
                    adapter.ConnectWithPasswordCredentialAsync(&network, automatic, &credential)?
                }
            };
            finish(&asked, JOIN)?.map(|answer| answer.ConnectionStatus()).transpose()
        };
        connect().map_err(failed)?.map_or(Err(JoinError::TimedOut), |status| join_outcome(status.0))
    }

    /// WinRT has no word for it. A profile that WinRT made has the name of its SSID.
    fn forget(&self, ssid: &str) -> Result<()> {
        com::ensure();
        let Some(adapter) = first_adapter()? else { return Ok(()) };
        let id = adapter.NetworkAdapter().and_then(|adapter| adapter.NetworkAdapterId()).map_err(words)?;
        let (mut version, mut client) = (0, HANDLE::default());
        // SAFETY: both values are written where told. 2: every Windows since Vista.
        checked(unsafe { WlanOpenHandle(2, None, &raw mut version, &raw mut client) })?;
        let name = HSTRING::from(ssid);
        // SAFETY: `client` is open; the id and the name, which ends with a zero, outlive the call.
        let deleted = unsafe { WlanDeleteProfile(client, &raw const id, PCWSTR(name.as_ptr()), None) };
        // SAFETY: opened above, and not used after this.
        unsafe { WlanCloseHandle(client, None) };
        if deleted == ERROR_NOT_FOUND.0 { Ok(()) } else { checked(deleted) }
    }

    fn leave(&self) -> Result<()> {
        com::ensure();
        first_adapter()?.ok_or(Error::Unavailable)?.Disconnect().map_err(words)
    }

    fn radio(&self) -> Result<Option<bool>> {
        let Some(radio) = first_radio()? else { return Ok(None) };
        Ok(is_on(radio.State().map_err(words)?))
    }

    fn set_radio(&self, on: bool) -> std::result::Result<Option<bool>, RadioError> {
        let failed = |error| RadioError::Refused(words(error).to_string());
        let radio = first_radio().map_err(|error| RadioError::Refused(error.to_string()))?;
        let radio = radio.ok_or_else(|| RadioError::Refused("There is no Wi-Fi on this PC.".to_owned()))?;
        if radio.State().map_err(failed)? == RadioState::Disabled {
            return Err(RadioError::Blocked);
        }
        let wanted = if on { RadioState::On } else { RadioState::Off };
        let answer = radio.SetStateAsync(wanted).and_then(|asked| asked.join()).map_err(failed)?;
        if answer != RadioAccessStatus::Allowed {
            return Err(RadioError::Refused("Windows refused to switch the radio.".to_owned()));
        }
        Ok(is_on(radio.State().map_err(failed)?))
    }

    fn adapters(&self) -> Result<Vec<Adapter>> {
        com::ensure();
        let mut adapters = adapters::list()?;
        if let Some(wifi) = adapters.iter_mut().find(|adapter| adapters::is_joined_wifi(adapter)) {
            // Without the service of Wi-Fi the cable is still there to show.
            match first_adapter() {
                Ok(adapter) => {
                    wifi.ssid = adapter.map(|adapter| joined(&adapter)).filter(|ssid| !ssid.is_empty());
                }
                Err(error) => log::warn!("the name of the Wi-Fi network cannot be read: {error}"),
            }
        }
        Ok(adapters)
    }

    /// Windows 11 24H2 asks the player whether a program may know where the PC is, in a window.
    fn scan_asks_first(&self) -> bool {
        const WINDOWS_11_24H2: u32 = 26_100;
        windows_build().is_none_or(|build| build >= WINDOWS_11_24H2)
    }

    fn trust_network(&self, ssid: &str) -> Result<Option<String>> {
        let adapters = self.adapters()?;
        let joined = adapters.iter().find(|adapter| adapter.ssid.as_deref() == Some(ssid));
        joined.map_or(Ok(None), |adapter| home_network::make_private(&adapter.name))
    }
}

/// The answer of Windows. `None`: it took more than `limit`, and is told to stop. Left alone it could still
/// succeed after the player read that it failed.
pub fn finish<T: RuntimeType + 'static>(
    asked: &IAsyncOperation<T>,
    limit: Duration,
) -> windows::core::Result<Option<T>> {
    let end = Instant::now() + limit;
    while asked.Status()? == AsyncStatus::Started {
        if Instant::now() >= end {
            asked.Cancel()?;
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(50));
    }
    asked.join().map(Some)
}

fn words(error: windows::core::Error) -> Error {
    Error::other(error.message())
}

fn checked(code: u32) -> Result<()> {
    if code == ERROR_SUCCESS.0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(code as i32).into()) }
}

/// Not `GetVersionExW`, which tells a program only of the Windows its manifest knows.
fn windows_build() -> Option<u32> {
    let mut text = [0_u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the names are constants; `text` has the size given, in bytes.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    answer.ok().ok()?;
    String::from_utf16_lossy(&text).trim_end_matches('\0').parse().ok()
}

fn first_adapter() -> Result<Option<WiFiAdapter>> {
    let adapters = WiFiAdapter::FindAllAdaptersAsync().and_then(|asked| asked.join()).map_err(words)?;
    Ok(adapters.into_iter().next())
}

fn heard(adapter: &WiFiAdapter) -> windows::core::Result<Vec<WiFiAvailableNetwork>> {
    Ok(adapter.NetworkReport()?.AvailableNetworks()?.into_iter().collect())
}

/// The SSID it is on, empty for none.
fn joined(adapter: &WiFiAdapter) -> String {
    let ask = || {
        let profile = adapter.NetworkAdapter()?.GetConnectedProfileAsync()?.join()?;
        if profile.IsWlanConnectionProfile()? {
            profile.WlanConnectionProfileDetails()?.GetConnectedSsid()
        } else {
            Ok(HSTRING::new())
        }
    };
    // No profile is an error too.
    ask().unwrap_or_default().to_string_lossy()
}

fn read(network: &WiFiAvailableNetwork, joined: &str) -> windows::core::Result<AccessPoint> {
    let ssid = network.Ssid()?.to_string_lossy();
    let frequency_mhz = u32::try_from(network.ChannelCenterFrequencyInKilohertz()? / 1000).unwrap_or(0);
    Ok(AccessPoint {
        signal: percent_of(network.NetworkRssiInDecibelMilliwatts()?),
        security: security(network.SecuritySettings()?.NetworkAuthenticationType()?.0).to_owned(),
        channel: channel_of(frequency_mhz),
        frequency_mhz,
        rate: String::new(),
        is_connected: !ssid.is_empty() && ssid == joined,
        ssid,
    })
}

/// As the list of Windows itself: -100 dBm is 0 and -50 is 100.
fn percent_of(dbm: f64) -> u8 {
    (2.0 * (dbm + 100.0)).round().clamp(0.0, 100.0) as u8
}

/// 0: not a frequency of Wi-Fi.
fn channel_of(mhz: u32) -> u32 {
    match mhz {
        2484 => 14,
        2412..2484 => (mhz - 2407) / 5,
        5150..5925 => (mhz - 5000) / 5,
        5925..=7125 => (mhz - 5950) / 5,
        _ => 0,
    }
}

/// `NetworkAuthenticationType`. Empty: no password to type.
fn security(kind: i32) -> &'static str {
    match kind {
        // None, open, and OWE, which encrypts without a password.
        0 | 2 | 12 => "",
        3 => "WEP",
        4 => "WPA Enterprise",
        5 => "WPA",
        7 => "WPA2 Enterprise",
        8 => "WPA2",
        10 | 13 => "WPA3 Enterprise",
        11 => "WPA3",
        _ => "Secured",
    }
}

/// `WiFiConnectionStatus`.
fn join_outcome(status: i32) -> std::result::Result<(), JoinError> {
    let why = match status {
        1 => return Ok(()),
        3 => return Err(JoinError::WrongPassword),
        5 => return Err(JoinError::TimedOut),
        2 => "Access to this network was revoked",
        4 => "The network is out of range",
        6 => "This network's sign-in method is not supported",
        _ => "Connection failed",
    };
    Err(JoinError::Refused(why.to_owned()))
}

fn first_radio() -> Result<Option<Radio>> {
    com::ensure();
    if Radio::RequestAccessAsync().and_then(|asked| asked.join()).map_err(words)?
        != RadioAccessStatus::Allowed
    {
        return Err(Error::Denied);
    }
    let radios = Radio::GetRadiosAsync().and_then(|asked| asked.join()).map_err(words)?;
    Ok(radios.into_iter().find(|radio| radio.Kind().is_ok_and(|kind| kind == RadioKind::WiFi)))
}

/// One that is blocked below Windows is off. `None`: Windows does not know.
fn is_on(state: RadioState) -> Option<bool> {
    match state {
        RadioState::On => Some(true),
        RadioState::Off | RadioState::Disabled => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_windows_become_ours() {
        assert_eq!([-120.0, -100.0, -75.0, -50.0, -20.0].map(percent_of), [0, 0, 50, 100, 100]);
        let channels = [2412, 2437, 2472, 2484, 5180, 5825, 5955, 7115, 900].map(channel_of);
        assert_eq!(channels, [1, 6, 13, 14, 36, 165, 1, 233, 0]);
        assert_eq!([2, 12, 8, 11, 99].map(security), ["", "", "WPA2", "WPA3", "Secured"]);
    }

    #[test]
    fn a_wrong_password_is_told_apart() {
        assert_eq!((join_outcome(1), join_outcome(3)), (Ok(()), Err(JoinError::WrongPassword)));
        let far = JoinError::Refused("The network is out of range".to_owned());
        assert_eq!((join_outcome(4), join_outcome(5)), (Err(far), Err(JoinError::TimedOut)));
    }

    // spec 08 R81
    #[test]
    fn a_blocked_radio_is_off_and_an_unknown_one_is_neither() {
        let states = [RadioState::On, RadioState::Off, RadioState::Disabled, RadioState::Unknown];
        assert_eq!(states.map(is_on), [Some(true), Some(false), Some(false), None]);
    }
}
