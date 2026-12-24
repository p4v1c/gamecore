//! BlueZ: pads wake the PC and are switched off before it sleeps; a mouse that is moved wakes nothing.
//!
//! Any account may do this over the system bus. The USB port of the radio is root's: `gamecore-wake-setup`.

use std::{collections::HashMap, thread, time::Duration};

use zbus::{Connection, OwnedObjectPath, Variant, fdo::ManagedObjects};

use crate::{Error, Result, WakePad};

/// BlueZ answers a `Disconnect` once the link is down.
const LIMIT: Duration = Duration::from_secs(5);
const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const PAD_ICON: &str = "input-gaming";
/// Never taken for a pad, whatever else is said of them.
const NOT_PADS: [&str; 3] = ["input-keyboard", "input-mouse", "input-tablet"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Device {
    path: String,
    address: String,
    icon: String,
    is_connected: bool,
    /// `None`: it cannot wake a PC.
    may_wake: Option<bool>,
}

impl Device {
    /// The ones we play with count too: some pads come without the icon.
    fn is_pad(&self, pads: &[WakePad]) -> bool {
        let is_known = || {
            let addresses = pads.iter().filter_map(|pad| pad.address.as_deref());
            addresses.into_iter().any(|address| address.eq_ignore_ascii_case(&self.address))
        };
        !self.is_other_input() && (self.icon == PAD_ICON || is_known())
    }

    fn is_other_input(&self) -> bool {
        NOT_PADS.contains(&self.icon.as_str())
    }
}

pub fn allow_wake(pads: &[WakePad]) -> Result<()> {
    zbus::block_on(async {
        let bus = connect().await?;
        for (device, is_allowed) in wake_changes(&paired(&bus).await?, pads) {
            let words = if is_allowed { "may now" } else { "can no longer" };
            let value = Variant::from(is_allowed);
            let body = (DEVICE, "WakeAllowed", value);
            let set = bus.call_method(
                Some(BLUEZ),
                device.path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "Set",
                &body,
            );
            // One that refuses does not stop the others.
            match set.await {
                Ok(_) => log::info!("{} {words} wake the PC", device.icon),
                Err(error) => log::warn!("{}: may wake {is_allowed}: {error}", device.icon),
            }
        }
        Ok(())
    })
}

/// All at once: the PC waits for this before it sleeps. A pad told so switches itself off; left to the end of
/// the radio, an Xbox one calls back at once and wakes the PC.
pub fn disconnect(pads: &[WakePad]) -> Result<usize> {
    let devices = zbus::block_on(async { paired(&connect().await?).await })?;
    let connected = devices.iter().filter(|device| device.is_connected && device.is_pad(pads));
    Ok(thread::scope(|scope| {
        let asked: Vec<_> = connected.map(|device| scope.spawn(|| turn_off(device))).collect();
        asked.into_iter().map(|answer| usize::from(answer.join().unwrap_or(false))).sum()
    }))
}

fn turn_off(device: &Device) -> bool {
    let asked = zbus::block_on(async {
        let bus = connect().await?;
        let call = bus.call_method(Some(BLUEZ), device.path.as_str(), Some(DEVICE), "Disconnect", &());
        call.await.map_err(Error::other)
    });
    asked.inspect_err(|error| log::warn!("a pad stays on: {error}")).is_ok()
}

/// Pads that may not wake the PC yet, and the keyboards and mice that still may.
fn wake_changes<'a>(paired: &'a [Device], pads: &[WakePad]) -> Vec<(&'a Device, bool)> {
    let change = |device: &'a Device| match device.may_wake? {
        false if device.is_pad(pads) => Some((device, true)),
        true if device.is_other_input() => Some((device, false)),
        _ => None,
    };
    paired.iter().filter_map(change).collect()
}

async fn connect() -> Result<Connection> {
    let builder = zbus::connection::Builder::system().method_timeout(LIMIT);
    builder.build().await.map_err(Error::other)
}

async fn paired(bus: &Connection) -> Result<Vec<Device>> {
    let reply = bus
        .call_method(Some(BLUEZ), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &())
        .await
        .map_err(Error::other)?;
    let objects: ManagedObjects = reply.body().deserialize().map_err(Error::other)?;
    Ok(objects.iter().filter_map(|(path, interfaces)| read_paired(path, interfaces)).collect())
}

fn read_paired<K: AsRef<str> + std::hash::Hash + Eq, V: std::ops::Deref<Target = Variant<'static>>>(
    path: &OwnedObjectPath,
    interfaces: &HashMap<K, HashMap<String, V>>,
) -> Option<Device> {
    let (_, properties) = interfaces.iter().find(|(name, _)| name.as_ref() == DEVICE)?;
    let text = |name: &str| match properties.get(name).map(|value| &**value) {
        Some(Variant::Str(text)) => text.as_str().to_owned(),
        _ => String::new(),
    };
    let flag = |name: &str| match properties.get(name).map(|value| &**value) {
        Some(Variant::Bool(flag)) => Some(*flag),
        _ => None,
    };
    (flag("Paired") == Some(true)).then(|| Device {
        path: path.as_str().to_owned(),
        address: text("Address"),
        icon: text("Icon"),
        is_connected: flag("Connected") == Some(true),
        may_wake: flag("WakeAllowed"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "02:00:00:00:00:AA";

    fn device(icon: &str, may_wake: Option<bool>) -> Device {
        let icon = icon.to_owned();
        Device { address: ADDRESS.to_owned(), icon, is_connected: true, may_wake, ..Device::default() }
    }

    fn on_roster() -> Vec<WakePad> {
        let address = Some(ADDRESS.to_lowercase());
        vec![WakePad { address, is_wired: false, vendor: 0x054c, product: 0x0ce6 }]
    }

    fn change(device: &Device, pads: &[WakePad]) -> Option<bool> {
        wake_changes(std::slice::from_ref(device), pads).first().map(|(_, is_allowed)| *is_allowed)
    }

    // spec 08 R54
    #[test]
    fn only_a_pad_still_refused_is_allowed() {
        assert_eq!(change(&device(PAD_ICON, Some(false)), &[]), Some(true));
        assert_eq!(change(&device(PAD_ICON, Some(true)), &[]), None);
        assert_eq!(change(&device(PAD_ICON, None), &[]), None);
        assert_eq!(change(&device("", Some(false)), &[]), None);
        assert_eq!(change(&device("", Some(false)), &on_roster()), Some(true));
        assert_eq!(change(&device("audio-headset", Some(true)), &[]), None);
    }

    // spec 08 R54, R55
    #[test]
    fn keyboards_and_mice_wake_nothing_even_on_the_roster() {
        for icon in NOT_PADS {
            assert_eq!(change(&device(icon, Some(true)), &on_roster()), Some(false));
            assert_eq!(change(&device(icon, Some(false)), &on_roster()), None);
        }
    }

    // spec 08 R57
    #[test]
    fn a_pad_without_an_address_names_no_device() {
        let wired = WakePad { address: None, is_wired: true, vendor: 1, product: 2 };
        assert!(!Device::default().is_pad(&[wired]));
    }

    // spec 08 R58
    #[test]
    fn a_speaker_is_no_pad() {
        assert!(!device("audio-card", None).is_pad(&[]));
        assert!(!device("input-mouse", None).is_pad(&on_roster()));
        assert!(device("", None).is_pad(&on_roster()));
    }

    #[test]
    fn only_paired_devices_are_read() {
        let path = OwnedObjectPath::try_from("/org/bluez/hci0/dev_02_00_00_00_00_AA").unwrap();
        let read = |is_paired: bool| {
            let mut properties: HashMap<String, Box<Variant<'static>>> = HashMap::new();
            for (name, value) in [("Paired", is_paired), ("Connected", true), ("WakeAllowed", false)] {
                properties.insert(name.to_owned(), Box::new(Variant::from(value)));
            }
            for (name, value) in [("Address", ADDRESS), ("Icon", PAD_ICON)] {
                properties.insert(name.to_owned(), Box::new(Variant::from(value)));
            }
            read_paired(&path, &HashMap::from([(DEVICE, properties)]))
        };
        let wanted = Device { path: path.as_str().to_owned(), ..device(PAD_ICON, Some(false)) };
        assert_eq!(read(true), Some(wanted));
        assert_eq!(read(false), None);
    }
}
