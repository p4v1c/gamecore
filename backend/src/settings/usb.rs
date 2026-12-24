//! What is plugged in, and the adapter a console needs. Spec 08 §1.13.

use crate::{App, foundation::paths::Paths, packs::Pack, server::Task};

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

pub fn background() -> Vec<Task> {
    Vec::new()
}

/// The remark of a launch: an adapter this pack knows is there but cannot be used, and why. Blocks.
pub fn notice(_app: &App, _pack: &Pack) -> Option<String> {
    None
}
