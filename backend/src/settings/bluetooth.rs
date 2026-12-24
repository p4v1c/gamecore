//! Pads and speakers by Bluetooth. Spec 08 §1.10.

mod routes;
#[cfg(test)]
mod tests;

use std::time::Duration;

use platform::{Bluetooth, BluetoothDevice, Mac, PairError};

use crate::{
    App,
    foundation::{
        errors::{Error, Result},
        log_files::mask_mac,
        paths::Paths,
    },
    server::Task,
};

pub use routes::routes;

pub const SCAN: Duration = Duration::from_secs(10);
/// For what the system answers without asking a device.
const LIMIT: Duration = Duration::from_secs(12);
/// More than the 25 s the system gives a device, twice: it is paired, then connected.
const NEGOTIATION: Duration = Duration::from_secs(60);
const NO_ANSWER: &str = "The device did not answer in time";

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

pub fn background() -> Vec<Task> {
    Vec::new()
}

/// Nothing but an address reaches the system.
fn parse(address: &str) -> Result<Mac> {
    address.parse().map_err(|_| Error::bad_request("Not a Bluetooth address"))
}

/// Empty when the system does not say.
pub async fn paired(app: &App) -> Vec<BluetoothDevice> {
    listed(ask(app, LIMIT, |bluetooth| bluetooth.paired()).await)
}

/// What is in range and not paired, after a search of `SCAN`.
pub async fn scan(app: &App) -> Vec<BluetoothDevice> {
    listed(ask(app, SCAN + LIMIT, |bluetooth| bluetooth.scan(SCAN)).await)
}

/// Gives whether it is connected too. The error is the sentence for the player.
pub async fn pair(app: &App, address: Mac) -> std::result::Result<bool, String> {
    let shown = mask_mac(address.as_str());
    let answer = ask(app, NEGOTIATION, move |bluetooth| Ok(bluetooth.pair(&address))).await;
    let answer = answer.map_err(words).and_then(|answer| answer.map_err(why_not_paired));
    match &answer {
        Ok(is_connected) => log::info!("Bluetooth: {shown} is paired, connected: {is_connected}"),
        Err(why) => log::warn!("Bluetooth: {shown} is not paired: {why}"),
    }
    answer
}

fn why_not_paired(error: PairError) -> String {
    match error {
        PairError::NeedsPin => "This device asks for a PIN, which the box cannot type".to_owned(),
        PairError::TimedOut => NO_ANSWER.to_owned(),
        PairError::Refused(why) if why.is_empty() => "Pairing failed".to_owned(),
        PairError::Refused(why) => why,
    }
}

pub async fn connect(app: &App, address: Mac) -> std::result::Result<(), String> {
    let shown = mask_mac(address.as_str());
    let answer = ask(app, NEGOTIATION, move |bluetooth| match bluetooth.connect(&address) {
        // No call for it on this system: it may have connected by itself.
        Err(platform::Error::Unavailable) => {
            let is_it = |device: &BluetoothDevice| device.address == address && device.is_connected;
            if bluetooth.paired()?.iter().any(is_it) {
                return Ok(());
            }
            Err(platform::Error::other(
                "Windows connects it by itself: switch the device on, or press its connect button.",
            ))
        }
        answer => answer,
    });
    let answer = answer.await.map_err(words);
    if let Err(why) = &answer {
        log::warn!("Bluetooth: {shown} is not connected: {why}");
    }
    answer
}

/// One that is not connected is done.
pub async fn disconnect(app: &App, address: Mac) -> std::result::Result<(), String> {
    let shown = mask_mac(address.as_str());
    let answer = ask(app, LIMIT, move |bluetooth| {
        let is_it = |device: &BluetoothDevice| device.address == address && device.is_connected;
        if !bluetooth.paired()?.iter().any(is_it) || bluetooth.disconnect(&address)? {
            return Ok(());
        }
        Err(platform::Error::other("Windows keeps it connected: switch the device off."))
    });
    let answer = answer.await.map_err(words);
    if let Err(why) = &answer {
        log::warn!("Bluetooth: {shown} stays connected: {why}");
    }
    answer
}

/// The proof is the list, not what the system says of its own removal.
pub async fn forget(app: &App, address: Mac) -> std::result::Result<(), String> {
    let shown = mask_mac(address.as_str());
    let answer = ask(app, LIMIT, move |bluetooth| {
        let removal = bluetooth.forget(&address);
        if bluetooth.paired()?.iter().any(|device| device.address == address) {
            removal?;
            return Err(platform::Error::other("The device is still paired"));
        }
        Ok(())
    });
    let answer = answer.await.map_err(words);
    match &answer {
        Ok(()) => log::info!("Bluetooth: {shown} is forgotten"),
        Err(why) => log::warn!("Bluetooth: {shown} is still paired: {why}"),
    }
    answer
}

async fn ask<T: Send + 'static>(
    app: &App,
    limit: Duration,
    question: impl FnOnce(&dyn Bluetooth) -> platform::Result<T> + Send + 'static,
) -> Result<T> {
    let bluetooth = app.machine.bluetooth.clone();
    app.workers.run("Bluetooth", limit, move || question(&*bluetooth)).await
}

fn words(error: Error) -> String {
    match error {
        Error::Refused { status, .. } if status.as_u16() == 504 => NO_ANSWER.to_owned(),
        Error::Failed(cause) if matches!(cause.downcast_ref(), Some(platform::Error::TimedOut)) => {
            NO_ANSWER.to_owned()
        }
        error => error.words(),
    }
}

/// Those a person can recognise first, each part in the order of the alphabet.
fn listed(devices: Result<Vec<BluetoothDevice>>) -> Vec<BluetoothDevice> {
    let mut devices = devices.unwrap_or_else(|error| {
        log::warn!("Bluetooth: the devices cannot be read: {}", error.words());
        Vec::new()
    });
    for device in &mut devices {
        if device.name.trim().is_empty() {
            device.name = device.address.to_string();
        }
    }
    devices.sort_by_cached_key(|device| {
        // One without a name is called by its address, with `-` for `:`.
        let is_bare = device.name.replace('-', ":").eq_ignore_ascii_case(device.address.as_str());
        (is_bare, device.name.to_lowercase())
    });
    devices
}
