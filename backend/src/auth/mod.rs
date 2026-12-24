//! The password of the home network, its cookie, and the questions Caddy asks. Spec 01 §2.8, §2.11.

mod routes;

use std::process::ExitCode;

use crate::{App, foundation::paths::Paths, server::Task};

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

/// Whether a password was set. Without one the home network gets nothing. Blocks.
pub fn auth_required(_app: &App) -> bool {
    true
}

/// `gamecore auth-reset`: a new password, and every session ended.
pub fn reset_command(_args: &[String]) -> ExitCode {
    crate::cli::not_ready()
}
