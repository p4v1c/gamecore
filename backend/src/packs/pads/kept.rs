//! The settings of an emulator over the end of a game. Spec 07 §1.8.
//!
//! An emulator asked to leave writes its settings as it read them at its start: a pad connected during the
//! game would have lost its lines for the next one.

use std::path::PathBuf;

use platform::files;

use super::{behaviour, target};
use crate::{App, controllers, foundation::errors::Result, packs::LaunchPlan};

/// Taken before the emulator is asked to leave, given back once it has ended and before the saves of the
/// profile are released: their folders are named in the same file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the settings are given back by put_back"]
pub struct KeptSettings {
    path: PathBuf,
    bytes: Vec<u8>,
    roster: Vec<(Option<u8>, String)>,
}

/// `None`: GameCore writes no pad for this emulator. Blocks.
pub fn keep_settings(app: &App, plan: &LaunchPlan) -> Option<KeptSettings> {
    let pack = plan.pack.as_ref()?;
    behaviour(pack)?;
    let path = target(app, pack)?;
    // Not installed, or held: there is nothing to give back.
    let bytes = files::read_shared(&path).ok()?;
    Some(KeptSettings { path, bytes, roster: roster(app) })
}

impl KeptSettings {
    /// Blocks. Whatever it answers, the end of the game goes on.
    pub fn put_back(self, app: &App) -> Result<()> {
        // First: the pads must be written again also when the file could not be.
        if roster(app) != self.roster {
            controllers::request_reprofile(app);
        }
        if files::read_shared(&self.path)? != self.bytes {
            files::write_atomically(&self.path, &self.bytes)?;
        }
        Ok(())
    }
}

fn roster(app: &App) -> Vec<(Option<u8>, String)> {
    controllers::pads(app).into_iter().map(|pad| (pad.player, pad.key)).collect()
}
