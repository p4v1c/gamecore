//! A network with a sign-in page: noticed, shown and opened. Spec 08 §1.11.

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
