//! Pads written in the settings of an emulator, by the code its pack names. Spec 06; 07 §1.8, §1.15.
//!
//! Every function blocks, and writes only through the `Deadline`: a late one must never touch the files of
//! a game that has started. Only the lines of a player's pad are ever changed: every other byte stays.
//! The caller asks for nothing here while the automatic setup is off.

mod own_sdl;
pub mod playstation;
mod retroarch;
#[cfg(test)]
pub mod scenarios;
mod settings;
#[cfg(test)]
mod tests;

use std::time::Duration;

pub use own_sdl::{Launch, Pad};
pub use settings::Settings;
use settings::Write;

use super::{LaunchPlan, Pack, PadBehaviour, code, owner, settings_alone};
use crate::{
    App,
    controllers::ConnectedPad,
    foundation::{errors::Result, worker::Deadline},
};

/// Less than a launch gives to the numbers of the pads.
const ORDER: Duration = Duration::from_secs(2);

/// How the pads of one emulator are written: `pub struct Pads;` of a `catalog/<id>/pads.rs`.
///
/// It changes texts and nothing else: the engine reads, keeps a copy, checks the place and the time, and
/// writes. Each function may be called twice for one pad, first without the lock and then with it, so that a
/// slow SDL makes nobody wait: it must give the same answer for the same texts.
pub trait PadCode: Sync {
    /// Gives this player's place to this pad.
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer>;

    /// Gives this player the mapping the owner once made by hand for that model. `block` is the text of
    /// player 1 as an old version kept it. `None`: it is of no use, and the pad is set up as any other.
    fn restore(&self, _settings: &mut Settings<'_>, _pad: &Pad<'_>, _block: &str) -> Result<Option<Answer>> {
        Ok(None)
    }

    /// Whether `release` is written. `false`: settings for a pad that is not there drive nothing here.
    fn can_release(&self) -> bool {
        false
    }

    /// Frees this player's place. `occupied`: the players who still hold a pad, for a multitap.
    fn release(&self, _settings: &mut Settings<'_>, _player: u8, _occupied: &[u8]) -> Result<()> {
        Ok(())
    }

    /// Just before a start: corrects the numbers an SDL gives to the pads, where they are not those of the
    /// players.
    fn renumber(&self, _settings: &mut Settings<'_>, _launch: &Launch<'_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// What `settings` holds now is written, if it is another text.
    Done,
    /// Nothing is written, and why. The player is told that his pad is not set up, and it is tried again.
    Skipped(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PadOutcome {
    /// What was written, for the log.
    Written(String),
    /// The player's own settings were left alone, and why.
    Skipped(String),
    /// This emulator reads pads by itself, is not installed, or has these lines already.
    Nothing,
}

/// The code of a pack that owns its emulator. `None`: this emulator is told nothing about pads.
fn code_of(pack: &Pack) -> Option<&'static dyn PadCode> {
    let pads = pack.controllers.as_ref().filter(|pads| pads.max_players > 0)?;
    match pads.strategy {
        PadBehaviour::Retroarch => Some(&retroarch::RetroArch),
        PadBehaviour::Own => code::pads(pack.id.as_str()),
        PadBehaviour::None => None,
    }
}

pub fn can_release(pack: &Pack) -> bool {
    code_of(pack).is_some_and(PadCode::can_release)
}

fn takes(pack: &Pack, player: u8) -> bool {
    pack.controllers.as_ref().is_some_and(|pads| (1..=pads.max_players).contains(&player))
}

/// Sets one player's pad up.
pub fn generate(
    app: &App,
    pack: &Pack,
    player: u8,
    pad: &ConnectedPad,
    deadline: &Deadline,
) -> Result<PadOutcome> {
    match code_of(pack) {
        Some(code) => {
            let done = format!("{}: configured P{player}", pack.id);
            let pad = Pad::new(app, pack, player, pad);
            set_up(app, pack, &pad, deadline, done, |settings| code.set_up(settings, &pad).map(Some))
                .map(|outcome| outcome.unwrap_or(PadOutcome::Nothing))
        }
        None => Ok(PadOutcome::Nothing),
    }
}

/// Gives a block of player 1 to this player. `None`: the pack has no use for it.
pub fn restore(
    app: &App,
    pack: &Pack,
    player: u8,
    pad: &ConnectedPad,
    block: &str,
    deadline: &Deadline,
) -> Result<Option<PadOutcome>> {
    let Some(code) = code_of(pack) else { return Ok(Some(PadOutcome::Nothing)) };
    let done = format!("{}: saved mapping given back", pack.id);
    let pad = Pad::new(app, pack, player, pad);
    set_up(app, pack, &pad, deadline, done, |settings| code.restore(settings, &pad, block))
}

fn set_up(
    app: &App,
    pack: &Pack,
    pad: &Pad<'_>,
    deadline: &Deadline,
    done: String,
    work: impl Fn(&mut Settings<'_>) -> Result<Option<Answer>>,
) -> Result<Option<PadOutcome>> {
    if !pad.pad.device.is_pad || !takes(pack, pad.player) {
        return Ok(Some(PadOutcome::Nothing));
    }
    let written = match write(app, pack, deadline, work) {
        // A removed emulator leaves its settings behind, and has no SDL to ask.
        Err(_) if pad.is_for_nobody() => None,
        written => written?,
    };
    Ok(match written {
        None | Some((Some(Answer::Done), Write::Same)) => Some(PadOutcome::Nothing),
        Some((None, _)) => None,
        Some((Some(Answer::Skipped(why)), _)) => Some(PadOutcome::Skipped(format!("{}: {why}", pack.id))),
        Some((_, Write::Done)) => Some(PadOutcome::Written(done)),
        Some((_, Write::TooLate)) => {
            Some(PadOutcome::Skipped(format!("{}: no time left for P{}", pack.id, pad.player)))
        }
    })
}

/// Frees one player's place. `occupied`: the players who still hold a pad. Gives what was changed.
pub fn release(
    app: &App,
    pack: &Pack,
    player: u8,
    occupied: &[u8],
    deadline: &Deadline,
) -> Result<Vec<String>> {
    let Some(code) = code_of(pack).filter(|code| code.can_release() && takes(pack, player)) else {
        return Ok(Vec::new());
    };
    let work = |settings: &mut Settings<'_>| code.release(settings, player, occupied).map(|()| Answer::Done);
    let is_done = matches!(write(app, pack, deadline, |it| work(it).map(Some))?, Some((_, Write::Done)));
    Ok(is_done.then(|| format!("{}: released P{player}", pack.id)).into_iter().collect())
}

/// Writes the numbers the emulator's own SDL gives to the pads, just before the start.
pub fn renumber(app: &App, plan: &LaunchPlan, pads: &[ConnectedPad], deadline: &Deadline) -> Result<()> {
    let Some(pack) = plan.pack.as_ref().and_then(|pack| owner(app, &pack.id)) else { return Ok(()) };
    let Some(code) = code_of(&pack) else { return Ok(()) };
    let launch = Launch::new(app, plan, pads, ORDER);
    let work = |settings: &mut Settings<'_>| code.renumber(settings, &launch).map(|()| Some(Answer::Done));
    write(app, &pack, deadline, work).map(drop)
}

/// Other settings of an emulator, for the `prepare` of its `hooks.rs`: with the same care as a pad. `work` may
/// run twice. `false`: nothing was written.
pub fn edit(
    app: &App,
    pack: &Pack,
    deadline: &Deadline,
    work: impl Fn(&mut Settings<'_>) -> Result<()>,
) -> Result<bool> {
    let work = |settings: &mut Settings<'_>| work(settings).map(|()| Some(Answer::Done));
    Ok(matches!(write(app, pack, deadline, work)?, Some((_, Write::Done))))
}

/// Runs `work` on the settings, then writes them. `None`: the emulator has none on this PC.
fn write(
    app: &App,
    pack: &Pack,
    deadline: &Deadline,
    work: impl Fn(&mut Settings<'_>) -> Result<Option<Answer>>,
) -> Result<Option<(Option<Answer>, Write)>> {
    // Once without the lock: SDL is asked here, which may take seconds, and its answers are kept.
    let Some(mut settings) = Settings::of(app, pack) else { return Ok(None) };
    let answer = work(&mut settings)?;
    if !settings.is_changed() || answer != Some(Answer::Done) {
        return Ok(Some((answer, Write::Same)));
    }
    let _alone = settings_alone(app);
    let Some(mut settings) = Settings::of(app, pack) else { return Ok(None) };
    let answer = work(&mut settings)?;
    let written = if answer == Some(Answer::Done) { settings.save(deadline)? } else { Write::Same };
    Ok(Some((answer, written)))
}
