//! The picture around a game that does not fill the screen: which one, its window, and its routes.
//! Spec 05 §1.12. Only where `Machine::bezel_window` is there.

mod cascade;
mod drawn;
mod follow;
mod hole;
mod intake;
mod placed;
mod routes;
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde_json::{Map, Value};

use crate::{
    foundation::{RunId, json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use follow::{attach, shown};
pub use routes::routes;

/// The three files are read value by value: an odd one must not hide the others.
pub struct State {
    /// `{"nes": {"<identity of the game>": "off" or a file name}}`. Automatic is no entry.
    choices: JsonStore<Map<String, Value>>,
    /// Where emulators were seen to draw. The keys are made by `drawn::key`.
    corrections: JsonStore<Map<String, Value>>,
    /// `overlays.json`: the player's file, only read here.
    geometry: JsonStore<Map<String, Value>>,
    holes: Mutex<HashMap<PathBuf, hole::Measured>>,
    /// What is on the screen, and for whom.
    shown: Mutex<Option<(RunId, Value)>>,
    followed: Mutex<HashSet<RunId>>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            choices: JsonStore::new(paths.config_file("bezel-choices.json"), |_| {}),
            corrections: JsonStore::new(paths.config_file("bezel-corrections.json"), |_| {}),
            geometry: JsonStore::new(paths.config_file("overlays.json"), |_| {}),
            holes: Mutex::default(),
            shown: Mutex::default(),
            followed: Mutex::default(),
        }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("bezels", follow::attach_running)]
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
