//! Which BIOS files are there, and the folder where dropped files are filed by content. Spec 07 §1.10,
//! §1.11.

mod routes;

use serde_json::{Value, json};

use crate::{
    App,
    foundation::{PackId, paths::Paths},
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

/// `{"ok": bool | null, "systems": {id: status}}` for `GET /sysinfo`. `null`: could not tell. Blocks.
pub fn summary(_app: &App) -> Value {
    json!({"ok": null, "systems": {}})
}

/// The sentence that refuses a launch: a needed file is absent, or files are being filed. Blocks.
pub fn launch_blocker(_app: &App, _pack: &PackId) -> Option<String> {
    None
}
