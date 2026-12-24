//! A newer GameCore: is there one, and start `gamecore-setup update`. Spec 11 §1.16.

mod routes;

use crate::{foundation::paths::Paths, server::Task};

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
