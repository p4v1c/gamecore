//! The pads: who holds which, their batteries, the gestures GameCore keeps for itself, and the mapping
//! wizard. Spec 06.

mod routes;

use std::{path::PathBuf, process::ExitCode, time::Duration};

use serde::Serialize;

use crate::{
    App,
    foundation::{PackId, paths::Paths},
    server::Task,
};

pub use routes::routes;

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

/// One connected pad, and the player who holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedPad {
    pub device: platform::PadInfo,
    /// `aa:bb:cc:dd:ee:ff`, or `054c:0ce6` without an address: the name settings are kept under.
    pub key: String,
    /// The name shown on the TV.
    pub label: String,
    /// 1 to 4. `None`: connected after four others.
    pub player: Option<u8>,
}

/// A row of `gp:controllers` and of `GET /sysinfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PadBattery {
    pub name: String,
    pub label: String,
    pub player: Option<u8>,
    pub level: u8,
    pub charging: bool,
}

/// Every connected pad, players first. A snapshot: does not block.
pub fn pads(_app: &App) -> Vec<ConnectedPad> {
    Vec::new()
}

/// The pads whose battery is known. A snapshot: does not block.
pub fn batteries(_app: &App) -> Vec<PadBattery> {
    Vec::new()
}

/// Sets every connected pad up again in every emulator, at the next look at the pads: after a wake, or when an
/// emulator got new settings. Does not block.
pub fn request_reprofile(_app: &App) {}

/// Waits until every connected pad is set up in the emulators. Gives the labels of those that were not in
/// time.
pub async fn await_profiled(_app: &App, _limit: Duration) -> Vec<String> {
    Vec::new()
}

/// Frees, in this pack's settings only, the places of players who hold no pad.
pub async fn release_stale_slots(_app: &App, _pack: &PackId, _limit: Duration) {}

/// The file of `SDL_GAMECONTROLLERCONFIG_FILE`: the shipped mappings and the player's own.
pub fn mapping_file(_app: &App) -> Option<PathBuf> {
    None
}

/// `gamecore probe-sdl <question> <library>`: asks a foreign SDL in a process of its own.
pub fn probe_sdl_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
