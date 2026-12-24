//! What the tests of this feature share.

use std::sync::Arc;

use crate::{
    foundation::{GameKey, SystemId},
    packs::{LaunchPlan, Pack, PlanKind},
};

/// A game about to start.
pub fn plan(system: &str, key: &str, pack: Option<Arc<Pack>>) -> LaunchPlan {
    LaunchPlan {
        game: GameKey { game_key: key.to_owned(), system_id: SystemId::parse(system).unwrap() },
        kind: PlanKind::Game,
        label: system.to_uppercase(),
        pack,
        rom: Some(key.into()),
        program: "/usr/bin/emulator".into(),
        args: Vec::new(),
        env: Default::default(),
        folder: None,
        as_user: false,
        fullscreen: None,
        port: None,
    }
}
