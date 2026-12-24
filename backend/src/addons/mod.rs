//! The addons on this PC, what their command does, and the news they send to the interface. Spec 01 §2.7,
//! §2.13.
//!
//! An addon is a program of its own, with a page for phones. `gamecore-setup addon` installs them; the
//! server only starts it and reads the list it writes.

mod command;
mod operation;
mod routes;
#[cfg(test)]
mod tests;

use std::sync::atomic::AtomicBool;

use serde_json::{Map, Value};

use crate::{
    App,
    foundation::{json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use routes::routes;

pub struct State {
    /// Id to what `addon.json` said. Never written here.
    installed: JsonStore<Map<String, Value>>,
    /// Whether an install, an update or a removal is on its way.
    is_busy: AtomicBool,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            installed: JsonStore::new(paths.config_file("addons.json"), |_| {}),
            is_busy: AtomicBool::new(false),
        }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

/// Whether this addon is in `config/addons.json`. Blocks.
pub fn is_installed(app: &App, name: &str) -> bool {
    app.addons.installed.read().contains_key(name)
}

/// `[{"name": id, ...}]` by name, for the bar the pages of the addons share. Blocks.
fn installed(app: &App) -> Vec<Value> {
    let addons = app.addons.installed.read();
    let mut rows: Vec<_> = addons.iter().collect();
    rows.sort_by_key(|(name, _)| *name);
    let row = |(name, entry): (&String, &Value)| {
        let mut row = Map::from_iter([("name".to_owned(), Value::from(name.as_str()))]);
        row.extend(entry.as_object().cloned().unwrap_or_default());
        row.into()
    };
    rows.into_iter().map(row).collect()
}
