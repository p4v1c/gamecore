//! The pads: who holds which, their batteries, the gestures GameCore keeps for itself, and the mapping
//! wizard. Spec 06. How it fits together: `docs/architecture/controllers.md`.

mod activity;
mod autoconfig;
mod battery;
mod capture;
mod gestures;
pub mod inputs;
mod leave;
mod mapping_base;
mod mapping_line;
mod names;
mod profiling;
mod reconcile;
mod roster;
mod routes;
mod screen;
mod sdl_answers;
mod slots;
mod snapshots;
mod watch;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use platform::SdlVersion;
use serde::Serialize;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::{
    App,
    foundation::{self, PackId, json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use profiling::if_ours;
pub use routes::routes;
pub use sdl_answers::{ASK, same_pad};

pub struct State {
    roster: Mutex<roster::Roster>,
    autoconfig: JsonStore<autoconfig::Switch>,
    mappings: mapping_base::MappingBase,
    pub sdl: sdl_answers::SdlAnswers,
    capture: capture::Capture,
    /// Cancelled when the first events of the pads can come. Never, when no pad can be read.
    reader_started: CancellationToken,
    /// Cancelled when the first look has given the pads their places, or when nobody will ever look.
    first_look: CancellationToken,
    /// A pad came or left, or every one must be set up again.
    is_changed: Notify,
    /// Held while one emulator is written, and while the switch is turned: what is the owner's from now on is
    /// not written any more.
    writing: Mutex<()>,
    /// One gesture is answered at a time.
    answering: tokio::sync::Mutex<()>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            roster: Mutex::default(),
            autoconfig: autoconfig::store(paths),
            mappings: mapping_base::MappingBase::new(paths),
            sdl: sdl_answers::SdlAnswers::default(),
            capture: capture::Capture::default(),
            reader_started: CancellationToken::new(),
            first_look: CancellationToken::new(),
            is_changed: Notify::new(),
            writing: Mutex::default(),
            answering: tokio::sync::Mutex::default(),
        }
    }

    /// Never held across a question or a file.
    fn roster(&self) -> MutexGuard<'_, roster::Roster> {
        self.roster.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![
        Task::new("the controllers", watch::watch),
        Task::new("the players", reconcile::watch),
        Task::new("the batteries of the controllers", battery::watch),
    ]
}

/// One connected pad, and the player who holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedPad {
    pub device: platform::PadInfo,
    /// `aa:bb:cc:dd:ee:ff`, or `054c:0ce6` without an address: what settings remember a pad by. Two pads of
    /// one model without an address are one to them.
    pub key: String,
    /// The name the system gives, as messages show it.
    pub label: String,
    /// From 1, without a limit; emulators are set up for the first four. `None`: it has just come.
    pub player: Option<u8>,
    /// The name an emulator with SDL3 shows. `None`: nobody knows it. An emulator that finds pads by name must
    /// then be left alone: a name that is nearly right is a dead pad, and no message says so.
    pub sdl_name: Option<String>,
    /// How many pads of the same name are before this one.
    pub twin: u8,
}

impl ConnectedPad {
    pub fn new(device: platform::PadInfo) -> Self {
        let model = || format!("{}:{}", names::hex(device.vendor), names::hex(device.product));
        let key = device.address.clone().unwrap_or_else(model);
        Self { key, label: device.name.clone(), device, player: None, sdl_name: None, twin: 0 }
    }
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
pub fn pads(app: &App) -> Vec<ConnectedPad> {
    app.controllers.roster().pads().to_vec()
}

/// The pads whose battery is known. A snapshot: does not block.
pub fn batteries(app: &App) -> Vec<PadBattery> {
    let roster = app.controllers.roster();
    if roster.watch != roster::Watch::On {
        return Vec::new();
    }
    // The present levels, and not those of the last change of the roster.
    let pads = app.machine.pad_reader.pads().into_iter().filter(|pad| pad.is_pad);
    let row = |pad: platform::PadInfo| {
        let battery = pad.battery?;
        Some(PadBattery {
            player: roster.player_of(&pad),
            level: battery.percent,
            charging: battery.charging.unwrap_or(false),
            name: pad.device.0,
            label: pad.name,
        })
    };
    pads.filter_map(row).collect()
}

/// Sets every connected pad up again in every emulator, at the next look at the pads: after a wake, or when an
/// emulator got new settings. Does not block.
pub fn request_reprofile(app: &App) {
    app.controllers.roster().redo();
    app.controllers.is_changed.notify_one();
}

/// Waits until every connected pad is set up in the emulators. Gives the labels of those that were not in
/// time. An emulator reads its settings once, as it starts: written a second later, they are for the next time.
pub async fn await_profiled(app: &App, limit: Duration) -> Vec<String> {
    /// Costs a look at a list; what is waited for takes seconds.
    const LOOK_AGAIN: Duration = Duration::from_millis(100);
    let settled = async {
        while !app.controllers.roster().unsettled().is_empty() {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    };
    let _ = tokio::time::timeout(limit, settled).await;
    app.controllers.roster().unsettled()
}

/// Frees, in this pack's settings only, the places of players who hold no pad.
pub async fn release_stale_slots(app: &App, pack: &PackId, limit: Duration) {
    reconcile::free_places(app, Some(pack.clone()), limit).await;
}

/// Whether an SDL that is given `mapping_file` opens this pad as a controller: it knows the model, or the
/// owner has named its buttons. Blocks.
///
/// # Errors
/// SDL could not be asked, which says nothing of the pad: try again.
pub fn has_mapping(app: &App, pad: &ConnectedPad) -> foundation::errors::Result<bool> {
    let seen = app.controllers.sdl.find(app, SdlVersion::Sdl2, &pad.device)?;
    let is_known = seen.is_some_and(|seen| !seen.mapping.is_empty());
    Ok(is_known || inputs::inputs_of(app, pad, None, sdl_answers::ASK)?.is_some())
}

/// What the owner once made by hand for this model in the emulator of `pack`. Blocks.
pub fn kept_mapping(
    app: &App,
    pack: Option<&PackId>,
    pad: &ConnectedPad,
) -> foundation::errors::Result<Option<String>> {
    let found = snapshots::find(app, pack, pad.device.vendor, pad.device.product)?;
    Ok(found.and_then(|found| match found {
        snapshots::Snapshot::Kept(block) => Some(block),
        snapshots::Snapshot::OfAnotherPad(_) => None,
    }))
}

/// The file of `SDL_GAMECONTROLLERCONFIG_FILE`: the shipped mappings and the player's own. Blocks.
pub fn mapping_file(app: &App) -> Option<PathBuf> {
    app.controllers.mappings.served_file()
}

/// `gamecore probe-sdl <sdl2|sdl3> <library>`: asks an SDL in a process of its own. JSON on stdout.
pub fn probe_sdl_command(args: &[String]) -> ExitCode {
    let question = match args {
        [version, library] => SdlVersion::named(version).map(|version| (version, library)),
        _ => None,
    };
    let Some((version, library)) = question else {
        eprintln!("usage: gamecore probe-sdl <sdl2|sdl3> <library>");
        return ExitCode::from(2);
    };
    say(platform::sdl::probe(version, Path::new(library)).map(|pads| serde_json::to_string(&pads)))
}

/// `gamecore probe-joysticks`: a process of its own, because Windows misses in an old one the pads plugged in
/// since, and crashes on those taken away. JSON on stdout.
pub fn probe_joysticks_command() -> ExitCode {
    say(platform::probe_joysticks().map(|joysticks| serde_json::to_string(&joysticks)))
}

fn say(answer: platform::Result<serde_json::Result<String>>) -> ExitCode {
    match answer {
        Ok(Ok(json)) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Ok(Err(error)) => complain(&error),
        Err(error) => complain(&error),
    }
}

fn complain(error: &dyn std::fmt::Display) -> ExitCode {
    eprintln!("gamecore: {error}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests;
