//! What `nmcli -t` prints: fields between `:`, where a `:` or a `\` inside a value comes after a `\`.

use std::net::IpAddr;

use crate::{AccessPoint, Adapter, AdapterKind};

#[derive(Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub kind: String,
    pub is_connected: bool,
    /// The UUID of the profile it is on.
    pub profile: String,
}

/// `SSID,SIGNAL,SECURITY,ACTIVE,CHAN,FREQ,RATE`. A hidden network has no name and is left out.
pub fn access_points(answer: &str) -> Vec<AccessPoint> {
    let read = |line: &str| {
        let [ssid, signal, security, active, channel, frequency, rate] = fields(line)?;
        let number = |text: &str| text.split_whitespace().next().and_then(|word| word.parse().ok());
        (!ssid.trim().is_empty()).then(|| AccessPoint {
            signal: number(&signal).unwrap_or(0).min(100) as u8,
            security: if security == "--" { String::new() } else { security.trim().to_owned() },
            channel: number(&channel).unwrap_or(0),
            frequency_mhz: number(&frequency).unwrap_or(0),
            rate: rate.trim().replace("Mbit/s", "Mb/s"),
            is_connected: active == "yes",
            ssid,
        })
    };
    answer.lines().filter_map(read).collect()
}

/// `DEVICE,TYPE,STATE,CON-UUID`.
pub fn devices(answer: &str) -> Vec<Device> {
    let read = |line: &str| {
        let [name, kind, state, profile] = fields(line)?;
        // Also "connected (externally)".
        let is_connected = state.split_whitespace().next() == Some("connected");
        Some(Device { name, kind, is_connected, profile })
    };
    answer.lines().filter_map(read).collect()
}

/// `UUID,TYPE`: the ids of the Wi-Fi networks that are saved.
pub fn wifi_profiles(answer: &str) -> Vec<String> {
    let read = |line: &str| {
        let [id, kind] = fields(line)?;
        (kind == "802-11-wireless").then_some(id)
    };
    answer.lines().filter_map(read).collect()
}

/// `connection.uuid` and `802-11-wireless.ssid` of several profiles: those that are for `ssid`.
pub fn profiles_of(answer: &str, ssid: &str) -> Vec<String> {
    let mut id = None;
    let mut found = Vec::new();
    for (key, value) in answer.lines().filter_map(|line| line.split_once(':')) {
        match key {
            "connection.uuid" => id = Some(value.to_owned()),
            "802-11-wireless.ssid" if unescape(value) == ssid => found.extend(id.take()),
            _ => {}
        }
    }
    found
}

/// The values of a key, or of `key[1]`, `key[2]`: what `show` prints, one on each line. Those it cannot tell
/// are empty or `--`, and left out.
pub fn values<'a>(answer: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    let of_key = move |line: &'a str| {
        let (name, value) = line.split_once(':')?;
        (name.split('[').next() == Some(key)).then(|| unescape(value.trim()))
    };
    answer.lines().filter_map(of_key).filter(|value| !value.is_empty() && value != "--")
}

pub fn adapter(device: &Device, kind: AdapterKind, ssid: Option<String>, about: &str) -> Adapter {
    let addresses = |key| -> Vec<IpAddr> {
        let without_mask = |value: String| value.split('/').next()?.parse().ok();
        values(about, key).filter_map(without_mask).collect()
    };
    Adapter {
        name: device.name.clone(),
        kind,
        is_connected: device.is_connected,
        addresses: addresses("IP4.ADDRESS"),
        gateway: addresses("IP4.GATEWAY").first().copied(),
        dns: addresses("IP4.DNS"),
        mac: values(about, "GENERAL.HWADDR").next().unwrap_or_default(),
        ssid,
    }
}

/// `WIFI-HW,WIFI`. `None`: no Wi-Fi here. A switch that is off reads as off.
pub fn radio(answer: &str) -> Option<bool> {
    let [hardware, software] = fields(answer.trim())?;
    ["enabled", "disabled"]
        .contains(&hardware.as_str())
        .then(|| hardware == "enabled" && software == "enabled")
}

/// `None`: another number of fields.
fn fields<const N: usize>(line: &str) -> Option<[String; N]> {
    let mut found = vec![String::new()];
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        if letter == ':' {
            found.push(String::new());
        } else if let Some(field) = found.last_mut() {
            field.extend(if letter == '\\' { letters.next() } else { Some(letter) });
        }
    }
    found.try_into().ok()
}

fn unescape(value: &str) -> String {
    let mut letters = value.chars();
    let mut plain = String::new();
    while let Some(letter) = letters.next() {
        plain.extend(if letter == '\\' { letters.next() } else { Some(letter) });
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEARD: &str = r"Invented Home:82:WPA2:yes:36:5180 MHz:540 Mbit/s
Invented Home:61:WPA2:no:6:2437 MHz:130 Mbit/s
Cafe\: Free:47::no:1:2412 MHz:65 Mbit/s
Back\\slash:30:--:no:1:2412 MHz:65 Mbit/s
:40:WPA2:no:1:2412 MHz:65 Mbit/s
Error of some kind
Broken:x:WPA3:no:y:z:
";

    // spec 08 R79
    #[test]
    fn an_ssid_comes_back_word_for_word() {
        let points = access_points(HEARD);
        let names: Vec<_> = points.iter().map(|point| point.ssid.as_str()).collect();
        assert_eq!(names, ["Invented Home", "Invented Home", "Cafe: Free", r"Back\slash", "Broken"]);
        let home = AccessPoint {
            ssid: "Invented Home".to_owned(),
            signal: 82,
            security: "WPA2".to_owned(),
            channel: 36,
            frequency_mhz: 5180,
            rate: "540 Mb/s".to_owned(),
            is_connected: true,
        };
        assert_eq!(points[0], home);
        assert!(points[2].security.is_empty() && points[3].security.is_empty());
        assert_eq!((points[4].signal, points[4].channel, points[4].frequency_mhz), (0, 0, 0));
    }

    // spec 08 R78
    #[test]
    fn a_profile_is_found_by_its_ssid_and_not_by_its_name() {
        let saved = "a-1:802-11-wireless\nb-2:802-3-ethernet\nc-3:802-11-wireless\n";
        assert_eq!(wifi_profiles(saved), ["a-1", "c-3"]);
        let shown = "connection.uuid:a-1\n802-11-wireless.ssid:Cafe\\: Free\n\n\
            connection.uuid:c-3\n802-11-wireless.ssid:Home\n\nconnection.uuid:d-4\n802-11-wireless.ssid:Home\n";
        assert_eq!(profiles_of(shown, "Home"), ["c-3", "d-4"]);
        assert_eq!(profiles_of(shown, "Cafe: Free"), ["a-1"]);
        assert!(profiles_of(shown, "Home 1").is_empty());
    }

    // spec 08 R80
    #[test]
    fn an_adapter_keeps_every_dns_server_and_its_whole_mac() {
        let about = "GENERAL.HWADDR:02\\:00\\:00\\:00\\:00\\:10\nIP4.ADDRESS[1]:192.0.2.10/24\n\
            IP4.GATEWAY:192.0.2.1\nIP4.DNS[1]:192.0.2.1\nIP4.DNS[2]:192.0.2.53\n";
        let device = &devices("wlan0:wifi:connected:a-1\n")[0];
        let found = adapter(device, AdapterKind::Wifi, Some("Home".to_owned()), about);
        assert_eq!(found.mac, "02:00:00:00:00:10");
        assert_eq!(found.dns.iter().map(IpAddr::to_string).collect::<Vec<_>>(), ["192.0.2.1", "192.0.2.53"]);
        assert_eq!(found.addresses[0].to_string(), "192.0.2.10");
        assert_eq!(found.gateway.unwrap().to_string(), "192.0.2.1");

        let nothing = adapter(device, AdapterKind::Wifi, None, "GENERAL.HWADDR:\nIP4.GATEWAY:--\n");
        assert_eq!((nothing.gateway, nothing.mac.as_str(), nothing.dns.len()), (None, "", 0));
    }

    #[test]
    fn a_device_is_connected_by_its_first_word() {
        let list = "wlan0:wifi:connected:a\neth0:ethernet:connected (externally):b\neth1:ethernet:unavailable:\n\
            wlan1:wifi:connecting (getting IP configuration):c\n";
        let connected: Vec<_> = devices(list).iter().map(|device| device.is_connected).collect();
        assert_eq!(connected, [true, true, false, false]);
    }

    // spec 08 R81
    #[test]
    fn no_radio_is_none_and_a_blocked_one_is_off() {
        assert_eq!(radio("enabled:enabled\n"), Some(true));
        assert_eq!(radio("enabled:disabled\n"), Some(false));
        assert_eq!(radio("disabled:enabled\n"), Some(false));
        assert_eq!(radio("missing:enabled\n"), None);
        assert_eq!(radio("nonsense"), None);
    }
}
