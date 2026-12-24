//! The password of the home network, its cookie, and the questions Caddy asks. Spec 01 §2.8, §2.11.
//!
//! The TV asks for none of this: it is on this PC, where nothing is locked. Caddy asks for every request
//! that comes from the home network.

mod attempts;
mod credentials;
mod own_names;
mod reset;
mod routes;
mod sign_in;
#[cfg(test)]
mod tests;

use std::sync::Mutex;

use crate::{App, foundation::paths::Paths, server::Task};

use attempts::Attempts;
use credentials::Credentials;
pub use reset::reset_command;
pub use routes::routes;

pub struct State {
    credentials: Credentials,
    /// Forgotten when the server stops.
    attempts: Mutex<Attempts>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self { credentials: Credentials::new(paths), attempts: Mutex::default() }
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

/// Whether a password was set. Without one the home network gets nothing. Blocks.
pub fn auth_required(app: &App) -> bool {
    app.auth.credentials.is_set()
}
