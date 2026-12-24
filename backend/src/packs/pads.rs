//! Pads written in the settings of an emulator, by the behaviour its pack names. Spec 06; 07 §1.8, §1.15.
//!
//! Every function blocks, and writes only through the `Deadline`: a late one must never touch the files of
//! a game that has started. Only the lines of a player's pad are ever changed: every other byte stays.
//! The caller asks for nothing here while the automatic setup is off.

mod retroarch;
#[cfg(test)]
mod tests;

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use platform::{Os, SdlQuestion, SdlVersion, files};

use super::{
    LaunchPlan, Pack, PadBehaviour, backup,
    merge::in_order,
    seed::{check_place, config_folder},
    settings_alone, tiles,
};
use crate::{
    App,
    controllers::{self, ConnectedPad},
    foundation::{PackId, errors::Result, worker::Deadline},
};

/// The copy of an emulator's settings from before GameCore wrote a pad in them.
const BACKUP: &str = "bak-ctrlmodel";

/// Less than a launch gives to the numbers of the pads.
const ORDER: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PadOutcome {
    /// What was written, for the log.
    Written(String),
    /// The player's own settings were left alone, and why.
    Skipped(String),
    /// This emulator reads pads by itself, is not installed, or has these lines already.
    Nothing,
}

/// The packs whose emulator is told about the pads, in the order they are set up.
///
/// An old pack that others took over is there only while its tile is.
pub fn profiled(app: &App) -> Vec<Arc<Pack>> {
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    // A grid that cannot be read leaves nobody out.
    let on_grid = tiles(app).ok();
    let has_tile = |id: &PackId| {
        on_grid.as_ref().is_none_or(|tiles| tiles.iter().any(|tile| tile.id.as_str() == id.as_str()))
    };
    let mut profiled: Vec<Arc<Pack>> = in_order(&packs)
        .into_iter()
        .filter(|pack| behaviour(pack).is_some() && (pack.superseded_by.is_empty() || has_tile(&pack.id)))
        .filter_map(|pack| packs.get(&pack.id).map(|found| found.pack.clone()))
        .collect();
    let order = |pack: &Pack| pack.controllers.as_ref().and_then(|pads| pads.order).unwrap_or(u32::MAX);
    profiled.sort_by(|a, b| (order(a), &a.id).cmp(&(order(b), &b.id)));
    profiled
}

/// Sets one player's pad up.
pub fn generate(
    app: &App,
    pack: &Pack,
    player: u8,
    pad: &ConnectedPad,
    deadline: &Deadline,
) -> Result<PadOutcome> {
    if !pad.device.is_pad || Settings::of(app, pack, player)?.is_none() {
        return Ok(PadOutcome::Nothing);
    }
    // SDL is asked before the file is held: it may take seconds. The lines are those of a mapped pad; any
    // other would get buttons that do something else.
    if !controllers::has_mapping(app, pad)? {
        return Ok(PadOutcome::Skipped(format!("{}: nobody knows the buttons of {}", pack.id, pad.label)));
    }
    let _alone = settings_alone(app);
    let Some(settings) = Settings::of(app, pack, player)? else { return Ok(PadOutcome::Nothing) };
    let new = retroarch::set_up(&settings.text, player)?;
    Ok(match settings.write(app, &new, deadline)? {
        Write::Same => PadOutcome::Nothing,
        Write::Done => PadOutcome::Written(format!("{}: configured P{player}", pack.id)),
        Write::TooLate => PadOutcome::Skipped(format!("{}: no time left for P{player}", pack.id)),
    })
}

/// Frees one player's place. `occupied`: the players who still hold a pad. Gives what was changed.
pub fn release(
    app: &App,
    pack: &Pack,
    player: u8,
    // A line of RetroArch says nothing of the other players; those of other emulators will.
    _occupied: &[u8],
    deadline: &Deadline,
) -> Result<Vec<String>> {
    let _alone = settings_alone(app);
    let Some(settings) = Settings::of(app, pack, player)? else { return Ok(Vec::new()) };
    let new = retroarch::without(&settings.text, player)?;
    let is_done = matches!(settings.write(app, &new, deadline)?, Write::Done);
    Ok(is_done.then(|| format!("{}: released P{player}", pack.id)).into_iter().collect())
}

/// The block the player changed by hand in the emulator, to give it back later. Written as player 1's.
pub fn capture(app: &App, pack: &Pack, player: u8) -> Result<Option<String>> {
    let Some(settings) = Settings::of(app, pack, player)? else { return Ok(None) };
    let block = retroarch::block_of(&settings.text, player)?;
    Ok((!block.is_empty()).then_some(block))
}

/// Gives a block of player 1 to this player.
pub fn restore(app: &App, pack: &Pack, player: u8, block: &str, deadline: &Deadline) -> Result<()> {
    let _alone = settings_alone(app);
    let Some(settings) = Settings::of(app, pack, player)? else { return Ok(()) };
    let new = retroarch::with_block(&settings.text, player, block)?;
    settings.write(app, &new, deadline).map(drop)
}

/// Writes the numbers the emulator's own SDL gives to the pads, just before the start. May change the
/// command of `plan`.
pub fn renumber(app: &App, plan: &mut LaunchPlan, pads: &[ConnectedPad], deadline: &Deadline) -> Result<()> {
    // On Linux every SDL gives them in the order they came, which is the one of the players.
    let is_numbered_otherwise = app.machine.capabilities.system == Os::Windows;
    let Some(pack) = plan.pack.as_ref().filter(|_| is_numbered_otherwise) else { return Ok(()) };
    // The order only matters between two, and asking makes a press wait.
    let order = if pads.len() > 1 { own_order(app, &plan.program) } else { None };
    let order = order.unwrap_or_else(|| retroarch::usual_order(pads));
    let _alone = settings_alone(app);
    let Some(settings) = Settings::of(app, pack, 1)? else { return Ok(()) };
    let new = retroarch::renumber(&settings.text, &retroarch::numbers(pads, &order))?;
    settings.write(app, &new, deadline).map(drop)
}

/// The pads as the SDL2 beside this program lists them. `None`: it cannot be asked.
fn own_order(app: &App, program: &Path) -> Option<Vec<retroarch::Numbered>> {
    let question = SdlQuestion {
        version: SdlVersion::Sdl2,
        library: Some(program.with_file_name("SDL2.dll")),
        mappings: None,
        hidapi: None,
        limit: ORDER,
    };
    match app.machine.pad_reader.ask_sdl(&question) {
        Ok(pads) if pads.is_empty() => None,
        Ok(pads) => Some(pads.iter().map(retroarch::Numbered::of).collect()),
        Err(error) => {
            log::warn!("{} could not list the pads: {error}", program.display());
            None
        }
    }
}

/// `None`: this emulator is told nothing about pads.
fn behaviour(pack: &Pack) -> Option<PadBehaviour> {
    let pads = pack.controllers.as_ref().filter(|pads| pads.max_players > 0)?;
    (pads.strategy != PadBehaviour::None).then_some(pads.strategy)
}

/// The file of the pack's emulator that names the pads.
struct Settings {
    path: PathBuf,
    text: String,
}

enum Write {
    Done,
    Same,
    TooLate,
}

impl Settings {
    /// `None`: nothing to do for this player: another emulator, more players than it has, or not installed.
    fn of(app: &App, pack: &Pack, player: u8) -> Result<Option<Self>> {
        let players = behaviour(pack).and(pack.controllers.as_ref()).map_or(0, |pads| pads.max_players);
        let Some(path) = target(app, pack).filter(|_| (1..=players).contains(&player)) else {
            return Ok(None);
        };
        let bytes = match files::read_shared(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(anyhow::anyhow!("{}: {error}", path.display()).into()),
        };
        let text = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{}: not text", path.display()))?;
        Ok(Some(Self { path, text }))
    }

    fn write(&self, app: &App, new: &str, deadline: &Deadline) -> Result<Write> {
        if new == self.text {
            return Ok(Write::Same);
        }
        if let Some(folder) = self.path.parent() {
            check_place(app, folder)?;
        }
        let written = deadline.commit(|| -> Result<()> {
            backup::keep_first(&self.path, BACKUP, self.text.as_bytes())?;
            Ok(files::write_atomically(&self.path, new.as_bytes())?)
        });
        Ok(match written.transpose()? {
            Some(()) => Write::Done,
            None => Write::TooLate,
        })
    }
}

/// The first of `controllers.target`.
fn target(app: &App, pack: &Pack) -> Option<PathBuf> {
    let name = pack.controllers.as_ref()?.target.first()?;
    Some(config_folder(app, pack)?.join(name))
}
