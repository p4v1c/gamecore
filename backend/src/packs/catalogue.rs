//! The catalogue as the installer sees it: every pack, the settings a pack brings, and its tile on the grid.
//! Spec 07 §1.1, §1.4, §1.7.

use std::{path::PathBuf, sync::Arc};

use super::Pack;
use crate::{
    App,
    foundation::{Error, PackId, errors::Result},
};

/// Who brought a pack: decides what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackOrigin {
    /// With the release.
    Shipped,
    /// Put in `config/catalog.d` by the owner.
    Local,
    /// By the signed channel.
    Remote,
}

#[derive(Debug, Clone)]
pub struct ListedPack {
    pub pack: Arc<Pack>,
    pub origin: PackOrigin,
    /// `assets/logos/nes.png`, as a tile names it. `None`: the pack has none.
    pub logo: Option<String>,
    /// The owner took its tile off: an update does not bring it back.
    pub is_removed: bool,
}

/// Every pack of this system, on the grid or not, in the order of the grid. Blocks the first time.
pub fn every_pack(_app: &App) -> Result<Vec<ListedPack>> {
    Err(Error::not_ready())
}

/// Which settings files of the pack's seed are already there, relative to the emulator's folder. Asked before the program is installed: those are
/// the player's, and `write_seed` leaves them alone. Blocks.
pub fn seed_files_present(_app: &App, _pack: &PackId) -> Result<Vec<PathBuf>> {
    Err(Error::not_ready())
}

/// Writes the settings of the pack that owns the emulator, but for the files in `keep`: none for
/// "reconfigure". What it replaces for the first time is copied beside. Blocks.
pub fn write_seed(_app: &App, _pack: &PackId, _keep: &[PathBuf]) -> Result<()> {
    Err(Error::not_ready())
}

/// Brings the grid in step with the catalogue and keeps what the owner changed. Gives a remark for each tile
/// that was not added. Blocks.
pub fn merge_grid(_app: &App) -> Result<Vec<String>> {
    Err(Error::not_ready())
}

/// The owner wants these: forgets that they were removed, then merges the grid. Blocks.
pub fn add_tiles(_app: &App, _packs: &[PackId]) -> Result<Vec<String>> {
    Err(Error::not_ready())
}

/// Takes these off the grid, and remembers it so that no update adds them. Also for a pack without a tile
/// whose emulator came with another one. Games and saves stay. Blocks.
pub fn remove_tiles(_app: &App, _packs: &[PackId]) -> Result<()> {
    Err(Error::not_ready())
}
