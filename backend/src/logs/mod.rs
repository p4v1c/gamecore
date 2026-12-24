//! The routes of the logs: how much, delete them, and what the interface reports. Spec 01 §2.5. The writer
//! is `foundation/logs.rs`.

mod routes;
#[cfg(test)]
mod tests;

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
