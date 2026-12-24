//! The picture around a game that does not fill the screen: which one, its window, and its routes.
//! Spec 05 §1.12. Only where `Machine::bezel_window` is there.

mod routes;

use crate::{
    App,
    foundation::{RunId, paths::Paths},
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

/// Shows the bezel of a game that has just been started, and follows its window until it ends.
pub async fn attach(_app: &App, _run: RunId) {}
