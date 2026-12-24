//! The mode of the TV, a change that goes back by itself, and the size of the interface. Spec 08 §1.8.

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

pub fn background() -> Vec<Task> {
    Vec::new()
}
