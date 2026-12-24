//! Everything needed to start one program, decided before anything is touched.

use std::{ffi::OsString, path::PathBuf, sync::Arc};

use platform::EnvChange;

use super::{Pack, TileFullscreen};
use crate::foundation::GameKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    Game,
    App,
    Port,
    /// The emulator's own window, opened to change the settings of one game.
    Settings,
}

/// Made by `packs::launch_plan` or `ports::plan`. `launch` completes the environment and starts it.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub game: GameKey,
    pub kind: PlanKind,
    /// The name for sentences: `PCSX2`, `YouTube`.
    pub label: String,
    /// `None`: a tile the owner added by hand.
    pub pack: Option<Arc<Pack>>,
    pub rom: Option<PathBuf>,
    pub program: PathBuf,
    /// With the ROM as the last one.
    pub args: Vec<OsString>,
    /// What the program needs, but not what `launch` gives to every game.
    pub env: EnvChange,
    /// `None`: the program's own folder on Windows, the server's on Linux.
    pub folder: Option<PathBuf>,
    /// Windows: with the player's rights, not the server's.
    pub as_user: bool,
    pub fullscreen: Option<TileFullscreen>,
    pub port: Option<PortScript>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortScript {
    pub path: PathBuf,
    /// Windows: of the text that was allowed. Checked again as it starts.
    pub sha256: Option<[u8; 32]>,
    /// Folders of its `gamecore-saves:` lines, in their order.
    pub saves: Vec<PathBuf>,
}
