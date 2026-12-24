//! Who plays here: profiles, their play time, their saves, and the settings of one game. Spec 04.

mod routes;

use std::time::Duration;

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};

use crate::{
    App,
    foundation::{
        Error, GameKey, ProfileId, RunId, SystemId, errors::Result, paths::Paths, worker::Deadline,
    },
    packs::LaunchPlan,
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

/// One person, as `config/profiles.json` and the routes write them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    /// Empty: a box where nobody made profiles.
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
    pub avatar: Option<String>,
    pub created: String,
    /// The first one, whose saves and hours stay where they were before profiles.
    pub primary: bool,
    /// Outer `None`: never chosen. Inner `None`: the built-in look, chosen.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_theme")]
    pub theme: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controllers: Option<Vec<ProfilePad>>,
}

/// A pad shown on a profile. Nothing follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePad {
    pub id: String,
    pub name: String,
}

/// A key that is there with `null` is a choice, unlike an absent one.
fn read_theme<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(from).map(Some)
}

/// Whose hours are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    ActiveProfile,
    Everybody,
}

/// A row of `/playtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayRow {
    #[serde(flatten)]
    pub game: GameKey,
    pub total_secs: u64,
    pub session_count: u64,
    /// Compared as text.
    pub last_played: Option<String>,
}

/// Saves placed for one run. The ledger on disk is what counts; this is only its news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub run: RunId,
    /// Added to the game's environment.
    pub env: Vec<(String, String)>,
}

/// Blocks.
pub fn active(_app: &App) -> Result<Profile> {
    Err(Error::not_ready())
}

/// Latest first. Blocks.
pub fn playtime(_app: &App, _scope: Scope) -> Result<Vec<PlayRow>> {
    Err(Error::not_ready())
}

/// Adds one session to the active profile. Blocks.
pub fn add_playtime(_app: &App, _game: &GameKey, _played: Duration, _ended: ZonedDateTime) -> Result<()> {
    Err(Error::not_ready())
}

/// Points the emulator, or the port, at the saves of the active profile. An error refuses the launch.
pub async fn place_saves(_app: &App, _run: RunId, _plan: &LaunchPlan) -> Result<Placement> {
    Err(Error::not_ready())
}

/// Gives the emulator its own places back. Nothing when a later run placed them.
pub async fn release_saves(_app: &App, _run: RunId) -> Result<()> {
    Err(Error::not_ready())
}

/// Waits until the emulator has written its last save. `false`: `limit` passed.
pub async fn wait_late_saves(_app: &App, _plan: &LaunchPlan, _limit: Duration) -> bool {
    true
}

/// Gives back the saves a power cut left placed, but those of an adopted game. Before the port opens.
pub async fn release_leftovers(_app: &App) -> Result<()> {
    Ok(())
}

/// Writes the settings kept for this game where its emulator reads them. Blocks.
pub fn apply_game_settings(_app: &App, _plan: &LaunchPlan, _deadline: &Deadline) -> Result<()> {
    Err(Error::not_ready())
}

/// Boot, step `playtime_repair`: hours filed under a file the library no longer lists. Gives the rows moved.
/// Blocks.
pub fn repair_playtime(_app: &App) -> Result<usize> {
    Ok(0)
}

/// Whether the saves of this system follow the profile. Blocks.
pub fn has_separate_saves(_app: &App, _system: &SystemId) -> bool {
    false
}
