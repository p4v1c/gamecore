//! Pads written in the settings of an emulator, by the behaviour its pack names. Spec 06; 07 §1.15.
//!
//! Every function blocks, and writes only through the `Deadline`: a late one must never touch the files of
//! a game that has started.

use super::{LaunchPlan, Pack};
use crate::{
    App,
    controllers::ConnectedPad,
    foundation::{Error, errors::Result, worker::Deadline},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PadOutcome {
    /// What was written, for the log.
    Written(String),
    /// The player's own settings were left alone, and why.
    Skipped(String),
    /// This emulator reads pads by itself.
    Nothing,
}

/// Sets one player's pad up.
pub fn generate(
    _app: &App,
    _pack: &Pack,
    _player: u8,
    _pad: &ConnectedPad,
    _deadline: &Deadline,
) -> Result<PadOutcome> {
    Err(Error::not_ready())
}

/// Frees one player's place. `occupied`: the players who still hold a pad. Gives what was changed.
pub fn release(
    _app: &App,
    _pack: &Pack,
    _player: u8,
    _occupied: &[u8],
    _deadline: &Deadline,
) -> Result<Vec<String>> {
    Err(Error::not_ready())
}

/// The block the player changed by hand in the emulator, to give it back later.
pub fn capture(_app: &App, _pack: &Pack, _player: u8) -> Result<Option<String>> {
    Err(Error::not_ready())
}

pub fn restore(_app: &App, _pack: &Pack, _player: u8, _block: &str, _deadline: &Deadline) -> Result<()> {
    Err(Error::not_ready())
}

/// Writes the numbers the emulator's own SDL gives to the pads, just before the start. May change the
/// command of `plan`.
pub fn renumber(
    _app: &App,
    _plan: &mut LaunchPlan,
    _pads: &[ConnectedPad],
    _deadline: &Deadline,
) -> Result<()> {
    Err(Error::not_ready())
}
