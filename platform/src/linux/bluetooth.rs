//! Linux: BlueZ, over the system bus. Any account may ask it.

mod agent;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, io, thread, time::Duration};

use zbus::{Connection, Variant, connection::Builder, fdo::ManagedObjects};

use crate::{Bluetooth, BluetoothDevice, Error, Mac, PairError, Result};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
/// For what BlueZ answers without asking a device.
const LIMIT: Duration = Duration::from_secs(5);
/// A device that sleeps, is far away, or waits for its own button.
const NEGOTIATION: Duration = Duration::from_secs(25);

#[derive(Default)]
pub struct LinuxBluetooth;

impl Bluetooth for LinuxBluetooth {
    fn paired(&self) -> Result<Vec<BluetoothDevice>> {
        zbus::block_on(async {
            let known = Known::read(&connect(Builder::system(), LIMIT).await?).await?;
            Ok(known.devices(true))
        })
    }

    fn scan(&self, time: Duration) -> Result<Vec<BluetoothDevice>> {
        zbus::block_on(async { scan(&connect(Builder::system(), LIMIT).await?, time).await })
    }

    fn pair(&self, address: &Mac) -> std::result::Result<bool, PairError> {
        zbus::block_on(async {
            let bus = connect(Builder::system(), NEGOTIATION).await.map_err(|error| refused(&error))?;
            pair(&bus, address).await
        })
    }

    fn connect(&self, address: &Mac) -> Result<()> {
        zbus::block_on(async {
            let bus = connect(Builder::system(), NEGOTIATION).await?;
            let known = Known::read(&bus).await?;
            trust_and_connect(&bus, known.path_of(address).ok_or_else(unknown)?).await
        })
    }

    fn disconnect(&self, address: &Mac) -> Result<bool> {
        zbus::block_on(async {
            let bus = connect(Builder::system(), LIMIT).await?;
            let known = Known::read(&bus).await?;
            let Some(path) = known.path_of(address) else { return Ok(true) };
            match call(&bus, path, DEVICE, "Disconnect", &()).await {
                Err(error) if short_name(&error) != Some("NotConnected") => Err(words(error)),
                _ => Ok(true),
            }
        })
    }

    fn forget(&self, address: &Mac) -> Result<()> {
        zbus::block_on(async { forget(&connect(Builder::system(), LIMIT).await?, address).await })
    }
}

/// `limit`: for each answer.
async fn connect(bus: Builder<'_>, limit: Duration) -> Result<Connection> {
    bus.method_timeout(limit).build().await.map_err(words)
}

/// What BlueZ remembers, with the path each thing is asked by. A PC can have two adapters, and one device
/// is then there twice: what is under an adapter that is on comes first.
struct Known {
    /// The one to search with.
    adapter: Option<String>,
    devices: Vec<(String, BluetoothDevice)>,
}

impl Known {
    async fn read(bus: &Connection) -> Result<Self> {
        let objects = "org.freedesktop.DBus.ObjectManager";
        let reply = call(bus, "/", objects, "GetManagedObjects", &()).await.map_err(words)?;
        let objects: ManagedObjects = reply.body().deserialize().map_err(words)?;
        let (mut adapters, mut devices) = (Vec::new(), Vec::new());
        for (path, interfaces) in &objects {
            for (name, properties) in interfaces {
                if name.as_str() == ADAPTER {
                    adapters.push((!flag(properties, "Powered"), path.as_str().to_owned()));
                } else if name.as_str() == DEVICE {
                    devices.extend(read_device(properties).map(|it| (path.as_str().to_owned(), it)));
                }
            }
        }
        adapters.sort();
        let rank = |path: &str| adapters.iter().position(|(_, adapter)| adapter_of(path) == adapter);
        devices.sort_by_cached_key(|(path, device)| (rank(path), !device.is_paired, path.clone()));
        Ok(Self { adapter: adapters.into_iter().next().map(|(_, path)| path), devices })
    }

    /// Those in that state, one for each address.
    fn devices(self, is_paired: bool) -> Vec<BluetoothDevice> {
        let mut devices = Vec::<BluetoothDevice>::new();
        for (_, device) in self.devices {
            if device.is_paired == is_paired && devices.iter().all(|known| known.address != device.address) {
                devices.push(device);
            }
        }
        devices
    }

    fn path_of(&self, address: &Mac) -> Option<&str> {
        self.devices.iter().find(|(_, device)| device.address == *address).map(|(path, _)| path.as_str())
    }
}

/// `/org/bluez/hci0` of `/org/bluez/hci0/dev_...`.
fn adapter_of(device: &str) -> &str {
    device.rsplit_once('/').map_or("", |(adapter, _)| adapter)
}

fn flag<V: std::ops::Deref<Target = Variant<'static>>>(properties: &HashMap<String, V>, name: &str) -> bool {
    matches!(properties.get(name).map(|value| &**value), Some(Variant::Bool(true)))
}

fn read_device<V: std::ops::Deref<Target = Variant<'static>>>(
    properties: &HashMap<String, V>,
) -> Option<BluetoothDevice> {
    let text = |name: &str| match properties.get(name).map(|value| &**value) {
        Some(Variant::Str(text)) => text.as_str().to_owned(),
        _ => String::new(),
    };
    Some(BluetoothDevice {
        address: text("Address").parse().ok()?,
        // Not `Name`: the owner may have given it another one. Without any it is the address, with `-`.
        name: text("Alias"),
        is_connected: flag(properties, "Connected"),
        is_paired: flag(properties, "Paired"),
    })
}

async fn scan(bus: &Connection, time: Duration) -> Result<Vec<BluetoothDevice>> {
    let known = Known::read(bus).await;
    // The system does not start BlueZ on a PC without an adapter.
    let known = known.map_err(|error| if error == not_running() { Error::Unavailable } else { error })?;
    let adapter = known.adapter.ok_or(Error::Unavailable)?;
    // It searches for as long as this connection lives.
    call(bus, &adapter, ADAPTER, "StartDiscovery", &()).await.map_err(words)?;
    thread::sleep(time);
    let heard = Known::read(bus).await;
    let _ = call(bus, &adapter, ADAPTER, "StopDiscovery", &()).await;
    Ok(heard?.devices(false))
}

/// `Ok(false)`: paired, and not awake yet.
async fn pair(bus: &Connection, address: &Mac) -> std::result::Result<bool, PairError> {
    let known = Known::read(bus).await.map_err(|error| refused(&error))?;
    let path = known.path_of(address).ok_or_else(|| refused(&unknown()))?;
    let agent = agent::register(bus, path).await.map_err(|error| refused(&words(error)))?;
    match call(bus, path, DEVICE, "Pair", &()).await {
        Ok(_) => {}
        Err(error) if short_name(&error) == Some("AlreadyExists") => {}
        Err(error) => {
            let _ = call(bus, path, DEVICE, "CancelPairing", &()).await;
            return Err(match (short_name(&error), words(error)) {
                _ if agent.was_asked_for_a_pin() => PairError::NeedsPin,
                (_, Error::TimedOut) | (Some("AuthenticationTimeout"), _) => PairError::TimedOut,
                (Some("AuthenticationFailed" | "AuthenticationRejected"), _) => PairError::NeedsPin,
                (_, error) => refused(&error),
            });
        }
    }
    Ok(trust_and_connect(bus, path).await.is_ok())
}

/// Trust only what has proved who it is: BlueZ then lets it come back by itself.
async fn trust_and_connect(bus: &Connection, path: &str) -> Result<()> {
    let trusted = (DEVICE, "Trusted", Variant::from(true));
    if let Err(error) = call(bus, path, "org.freedesktop.DBus.Properties", "Set", &trusted).await {
        log::warn!("a device is not trusted, and will not come back by itself: {error}");
    }
    call(bus, path, DEVICE, "Connect", &()).await.map(|_| ()).map_err(words)
}

async fn forget(bus: &Connection, address: &Mac) -> Result<()> {
    let known = Known::read(bus).await?;
    // One that stays does not save the others.
    let mut outcome = Ok(());
    for (path, _) in known.devices.iter().filter(|(_, device)| device.address == *address) {
        // First, and apart: a headset that plays answers late, and its removal then fails.
        let _ = call(bus, path, DEVICE, "Disconnect", &()).await;
        let device = zbus::ObjectPath::try_from(path.as_str()).map_err(words)?;
        let removed = call(bus, adapter_of(path), ADAPTER, "RemoveDevice", &device).await;
        outcome = removed.map(|_| ()).map_err(words).and(outcome);
    }
    outcome
}

async fn call<B: serde::Serialize + zbus::DynamicType>(
    bus: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message> {
    bus.call_method(Some(BLUEZ), path, Some(interface), method, body).await
}

fn unknown() -> Error {
    Error::other("The device is not in range. Scan again with it in pairing mode.")
}

fn not_running() -> Error {
    Error::other("Bluetooth is not running on this PC.")
}

fn refused(error: &Error) -> PairError {
    PairError::Refused(error.to_string())
}

/// `AuthenticationFailed` of `org.bluez.Error.AuthenticationFailed`.
fn short_name(error: &zbus::Error) -> Option<&'static str> {
    let zbus::Error::MethodError(name, ..) = error else { return None };
    let name = name.as_str().strip_prefix("org.bluez.Error.")?;
    [
        "AlreadyExists",
        "AuthenticationFailed",
        "AuthenticationRejected",
        "AuthenticationTimeout",
        "NotConnected",
    ]
    .into_iter()
    .find(|known| *known == name)
}

fn words(error: impl Into<zbus::Error>) -> Error {
    match error.into() {
        zbus::Error::InputOutput(error) if error.kind() == io::ErrorKind::TimedOut => Error::TimedOut,
        // The bus itself: nobody has the name of BlueZ.
        zbus::Error::FDO(error)
            if matches!(
                *error,
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
            ) =>
        {
            not_running()
        }
        zbus::Error::MethodError(name, words, _) => {
            Error::Other(words.filter(|words| !words.is_empty()).unwrap_or_else(|| name.to_string()))
        }
        error => Error::other(error),
    }
}
