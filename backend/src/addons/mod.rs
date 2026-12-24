//! The addons on this PC, what their command does, and the news they send to the interface. Spec 01 §2.7,
//! §2.13.

mod routes;

use crate::{App, foundation::paths::Paths, server::Task};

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

/// Whether this addon is in `config/addons.json`. Blocks.
pub fn is_installed(_app: &App, _name: &str) -> bool {
    false
}
