//! `gamecore-setup addon <...>`. Everything here blocks.

use std::{process::Command, time::Duration};

use platform::ask;
use serde_json::Value;

use crate::{
    App,
    foundation::{Error, errors::Result},
};

/// The folders are told, not guessed: a wrong one would be written in the service of every addon.
pub fn addon_command(app: &App, args: &[&str]) -> Command {
    let roots = app.paths.roots();
    let mut command = Command::new(app.paths.setup_program());
    command
        .arg("addon")
        .args(args)
        .env("GAMECORE_PATH", &roots.root)
        .env("GAMECORE_DATA", &roots.data)
        .env("GAMECORE_BACKEND_PORT", app.config.port.to_string());
    command
}

/// Its own answer to `list --json`. It may have to fetch the list first.
pub fn available(app: &App, limit: Duration) -> Result<Value> {
    let answer = ask(&mut addon_command(app, &["list", "--json"]), limit)
        .map_err(|error| Error::unavailable(format!("gamecore-addon CLI unavailable: {error}")))?;
    let failed = |why: &str| Error::unavailable(format!("gamecore-addon list failed: {why}"));
    if !answer.is_success() {
        return Err(failed(&answer.complaint()));
    }
    serde_json::from_str(&answer.stdout).map_err(|error| failed(&error.to_string()))
}
