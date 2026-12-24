//! Reads the grid itself until `library` and `packs` do: a tile added by hand, and the command it holds.
//! For the sandbox and the tests.
// ponytail: delete this file, and its two uses in `pipeline.rs`, once both packages are merged.

use std::{ffi::OsString, path::Path};

use platform::{EnvChange, files};

use crate::{
    App,
    foundation::{GameKey, SystemId},
    packs::{LaunchPlan, PlanKind, Tile},
};

/// Blocks.
pub fn tile(app: &App, system: &SystemId) -> Option<Tile> {
    ["systems.json", "apps.json"].iter().find_map(|name| {
        let rows: Vec<Tile> =
            serde_json::from_slice(&files::read_shared(&app.paths.config_file(name)).ok()?).ok()?;
        rows.into_iter().find(|tile| tile.id == *system)
    })
}

pub fn plan(tile: &Tile, game: &GameKey, rom: Option<&Path>) -> LaunchPlan {
    let words = tile.args.split_whitespace().map(OsString::from);
    LaunchPlan {
        game: game.clone(),
        kind: if tile.is_app() { PlanKind::App } else { PlanKind::Game },
        label: tile.label.clone(),
        pack: None,
        rom: rom.map(Path::to_owned),
        program: tile.path.clone().into(),
        args: words.chain(rom.map(|rom| rom.into())).collect(),
        env: EnvChange::default(),
        folder: None,
        as_user: false,
        fullscreen: tile.fullscreen.clone(),
        port: None,
    }
}
