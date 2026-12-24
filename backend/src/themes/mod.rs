//! The themes on this PC, and the one that is on. Spec 01 §2.6, §3.5.
//!
//! A theme is a folder of `config/themes/`. The interface runs its code; here only `theme.json` is read.

mod choice;
mod manifest;
mod routes;
#[cfg(test)]
mod tests;

use crate::{
    foundation::{json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use choice::{active, check, choose, shipped};
pub use routes::routes;

/// What themes may ask of the interface: one more for each thing added, as in
/// `frontend/src/lib/themeSdk.ts`.
pub const SDK_VERSION: i64 = 12;

pub struct State {
    choice: JsonStore<choice::Choice>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self { choice: JsonStore::new(paths.config_file("theme.json"), |_| {}) }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}
