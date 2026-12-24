//! The themes on this PC, and the one that is on. Spec 01 §2.6, §3.5.

mod routes;

use crate::{
    App,
    foundation::{Error, errors::Result, paths::Paths},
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

/// The theme on the screen. `None`: the built-in look. Blocks.
pub fn active(_app: &App) -> Option<String> {
    None
}

/// What a new box, or a new profile, shows. `None` when it does not load. Blocks.
pub fn shipped(_app: &App) -> Option<String> {
    None
}

/// Puts a theme on and tells the interface. Refused, with the reason, when it cannot be used. Blocks.
pub fn choose(_app: &App, _theme: Option<&str>) -> Result<()> {
    Err(Error::not_ready())
}
