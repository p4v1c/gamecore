//! Networks, their password, and the radio. Spec 08 §1.11.

mod routes;
#[cfg(test)]
mod tests;

use std::{cmp::Reverse, net::IpAddr, time::Duration};

use axum::http::StatusCode;
use platform::{AccessPoint, Adapter, AdapterKind, JoinError, RadioError};
use serde::Serialize;

use super::{home_network, portal};
use crate::{
    App,
    foundation::{
        errors::{Error, Result},
        paths::Paths,
    },
    server::Task,
};

pub use routes::routes;

/// Several questions, each with a limit of its own.
const LIMIT: Duration = Duration::from_secs(25);
/// Saved profiles, then the 45 s of the join.
const JOIN: Duration = Duration::from_secs(60);
/// The address comes a moment after the join: asked at once, a hotel would read as "offline".
const SETTLE: Duration = Duration::from_secs(3);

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

/// One network for each SSID, the present one first, then the strongest. Empty when the system does not say.
pub async fn networks(app: &App, rescan: bool) -> Vec<AccessPoint> {
    if !may_scan(app) {
        return Vec::new();
    }
    let wifi = app.machine.wifi.clone();
    let heard = app.workers.run("Wi-Fi", LIMIT, move || wifi.access_points(rescan)).await;
    one_per_ssid(heard.unwrap_or_else(|error| {
        log::warn!("Wi-Fi: the networks cannot be read: {}", error.words());
        Vec::new()
    }))
}

/// False: a search would open a question of the system over the interface. The installer of a console has
/// answered it; an application leaves the networks to the menu of the PC.
fn may_scan(app: &App) -> bool {
    app.config.is_console || !app.machine.wifi.scan_asks_first()
}

/// A house with several access points is one network: the one we are on counts, or else the strongest.
fn one_per_ssid(mut points: Vec<AccessPoint>) -> Vec<AccessPoint> {
    points.sort_by_key(|point| (!point.is_connected, Reverse(point.signal)));
    let mut networks = Vec::<AccessPoint>::new();
    for point in points {
        if networks.iter().all(|known| known.ssid != point.ssid) {
            networks.push(point);
        }
    }
    networks
}

/// Empty: not a frequency of Wi-Fi.
fn band_of(mhz: u32) -> &'static str {
    match mhz {
        5925.. => "6 GHz",
        4900.. => "5 GHz",
        2400.. => "2.4 GHz",
        _ => "",
    }
}

/// Every key is always there: a page prints what it reads.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Status {
    connected: bool,
    ssid: String,
    ip: String,
    iface: String,
    ethernet: Cable,
    /// `null`: this PC has no Wi-Fi, or does not say. No switch is drawn then.
    radio: Option<bool>,
    /// Whether the networks can be listed here.
    scan: bool,
    gateway: String,
    dns: Vec<IpAddr>,
    mac: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
struct Cable {
    connected: bool,
    iface: String,
    ip: String,
}

pub async fn status(app: &App) -> Status {
    let wifi = app.machine.wifi.clone();
    let read = move || Ok::<_, Error>((wifi.adapters(), wifi.radio()));
    let (adapters, radio) = app
        .workers
        .run("Wi-Fi", LIMIT, read)
        .await
        .unwrap_or_else(|error| (Err(platform::Error::other(error.words())), Ok(None)));
    let adapters = adapters.unwrap_or_else(|error| {
        log::warn!("the network adapters cannot be read: {error}");
        Vec::new()
    });
    let radio = radio.unwrap_or_else(|error| {
        log::warn!("Wi-Fi: the radio cannot be read: {error}");
        None
    });
    Status { radio, scan: may_scan(app), ..status_of(&adapters) }
}

fn status_of(adapters: &[Adapter]) -> Status {
    let first = |kind, must_be_connected: bool| {
        let is_it = move |it: &&Adapter| it.kind == kind && (it.is_connected || !must_be_connected);
        adapters.iter().find(is_it)
    };
    let ip = |adapter: &Adapter| adapter.addresses.iter().find(|ip| ip.is_ipv4()).map(IpAddr::to_string);
    let mut status = Status::default();
    if let Some(cable) = first(AdapterKind::Wired, true) {
        status.ethernet =
            Cable { connected: true, iface: cable.name.clone(), ip: ip(cable).unwrap_or_default() };
    }
    let Some(wifi) = first(AdapterKind::Wifi, true).or_else(|| first(AdapterKind::Wifi, false)) else {
        return status;
    };
    status.gateway = wifi.gateway.map(|gateway| gateway.to_string()).unwrap_or_default();
    status.dns.clone_from(&wifi.dns);
    status.mac.clone_from(&wifi.mac);
    if let Some(ssid) = wifi.ssid.as_ref().filter(|_| wifi.is_connected) {
        status.connected = true;
        status.ssid.clone_from(ssid);
        status.iface.clone_from(&wifi.name);
        status.ip = ip(wifi).unwrap_or_default();
    }
    status
}

/// An empty password is none: the system then uses the one it kept. On a task of its own: a page that leaves
/// drops its request, and what follows a join is still to be done.
pub async fn join(app: &App, ssid: String, password: String) -> std::result::Result<(), JoinError> {
    let answer = tokio::spawn(join_to_the_end(app.clone(), ssid, password)).await;
    answer.unwrap_or_else(|panic| Err(JoinError::Refused(panic.to_string())))
}

async fn join_to_the_end(app: App, ssid: String, password: String) -> std::result::Result<(), JoinError> {
    let wifi = app.machine.wifi.clone();
    let wanted = ssid.clone();
    // Also when nobody waits any more, this ends as it must: a refused password is not left saved.
    let work = move || {
        if let Err(refused) = wifi.can_join(&wanted) {
            return Ok(Err(refused));
        }
        let password = Some(password).filter(|password| !password.is_empty());
        let forget = || {
            // The saved one is the one just replaced, or just refused: it would be tried again.
            if password.is_some()
                && let Err(error) = wifi.forget(&wanted)
            {
                log::warn!("Wi-Fi: a saved password stays: {error}");
            }
        };
        forget();
        let answer = wifi.join(&wanted, password.as_deref());
        if answer.is_err() {
            forget();
        }
        Ok::<_, Error>(answer)
    };
    let answer = app.workers.run("Wi-Fi", JOIN, work).await.unwrap_or_else(|error| match error {
        Error::Refused { status: StatusCode::GATEWAY_TIMEOUT, .. } => Err(JoinError::TimedOut),
        error => Err(JoinError::Refused(error.words())),
    });
    match &answer {
        Ok(()) => {
            log::info!("Wi-Fi: joined a network");
            tokio::spawn(after_join(app, ssid, SETTLE));
        }
        Err(error) => log::warn!("Wi-Fi: not joined: {}", why_not_joined(error)),
    }
    answer
}

fn why_not_joined(error: &JoinError) -> &str {
    match error {
        JoinError::WrongPassword => "Wrong password",
        JoinError::TimedOut => "Connection timed out",
        JoinError::Refused(why) if why.is_empty() => "Connection failed",
        JoinError::Refused(why) => why,
    }
}

/// A hotel says "connected", then gives its sign-in page in place of the internet. The answer to the join does
/// not wait for this.
async fn after_join(app: App, ssid: String, settle: Duration) {
    tokio::time::sleep(settle).await;
    // "Offline" can be a sign-in page that has not answered yet: only a home is made private.
    if portal::announce(&app, &ssid).await.state != portal::Reach::Online {
        return;
    }
    let of_work = app.clone();
    let work = move || {
        home_network::trust(&of_work, &ssid);
        Ok::<_, Error>(())
    };
    if let Err(error) = app.workers.run("Wi-Fi", LIMIT, work).await {
        log::warn!("the network just joined: {}", error.words());
    }
}

pub async fn leave(app: &App) -> Result<()> {
    let wifi = app.machine.wifi.clone();
    app.workers
        .run("Wi-Fi", LIMIT, move || match wifi.leave() {
            Err(platform::Error::Unavailable) => Err(platform::Error::other("No Wi-Fi adapter")),
            answer => answer,
        })
        .await
}

/// Gives the state read back. `None`: the system does not say.
pub async fn set_radio(app: &App, on: bool) -> Result<Option<bool>> {
    let wifi = app.machine.wifi.clone();
    let answer = app.workers.run("Wi-Fi", LIMIT, move || Ok::<_, Error>(wifi.set_radio(on))).await?;
    let now = answer.map_err(why_not_switched)?;
    if on && now == Some(false) {
        return Err(why_not_switched(RadioError::Blocked));
    }
    log::info!("Wi-Fi: the radio is {}", if on { "on" } else { "off" });
    Ok(now)
}

fn why_not_switched(error: RadioError) -> Error {
    match error {
        RadioError::Blocked => Error::conflict("Wi-Fi is blocked by a hardware switch or the BIOS."),
        RadioError::TimedOut => {
            Error::refused(StatusCode::GATEWAY_TIMEOUT, "The Wi-Fi did not answer in time. Try again.")
        }
        RadioError::Refused(why) if why.is_empty() => {
            Error::refused(StatusCode::BAD_GATEWAY, "The Wi-Fi could not be switched.")
        }
        RadioError::Refused(why) => Error::refused(StatusCode::BAD_GATEWAY, why),
    }
}
