//! KDE on Wayland: its own timer darkens the screen, and only its own programs reach it. GameCore's console
//! session is another one (X11), so this is for GameCore opened as an application, or beside a desktop.

use std::{env, fs, os::unix::fs::FileTypeExt, path::PathBuf, process::Command, time::Duration};

use rustix::process::getuid;
use serde_json::{Value, json};

use super::run;
use crate::{Error, IdleTimers, Result, linux::session};

const TIMER: [&str; 8] = [
    "--file",
    "powerdevilrc",
    "--group",
    "AC",
    "--group",
    "Display",
    "--key",
    "TurnOffDisplayIdleTimeoutSec",
];
/// The name of the value in the note of the present edition.
const NOTED: &str = "previous";
const NEVER: &str = "-1";

/// `None`: no Wayland session.
pub fn wayland_command(program: &str) -> Option<Command> {
    // `wayland-0` nearly everywhere, but nobody promises it.
    let mut sockets: Vec<_> = fs::read_dir(runtime_folder())
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_socket()))
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().starts_with("wayland-"))
        .collect();
    sockets.sort();
    let mut command = session::command(program);
    command.env("WAYLAND_DISPLAY", sockets.first()?);
    Some(command)
}

fn runtime_folder() -> PathBuf {
    let given = env::var_os("XDG_RUNTIME_DIR").filter(|folder| !folder.is_empty());
    given.map_or_else(|| format!("/run/user/{}", getuid().as_raw()).into(), PathBuf::from)
}

pub fn never() -> IdleTimers {
    IdleTimers(json!({ NOTED: NEVER }))
}

pub fn read_timer() -> Result<Option<IdleTimers>> {
    let Some(mut command) = wayland_command("kreadconfig6") else { return Ok(None) };
    let answer = match run(command.args(TIMER)) {
        Err(Error::Unavailable) => return Ok(None),
        answer => answer?,
    };
    // Nothing: the player never chose, and there is no value to come back to.
    let value = answer.trim();
    Ok((!value.is_empty()).then(|| IdleTimers(json!({ NOTED: value }))))
}

pub fn write_timer(timers: &IdleTimers) -> Result<()> {
    let value = timers
        .0
        .get(NOTED)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::other("no timer of KDE in the note"))?;
    run(wayland_command("kwriteconfig6").ok_or(Error::Unavailable)?.args(write_args(value)))?;
    // Without this the desktop goes on with what it read when its session began.
    zbus::block_on(session_call(
        "org.kde.Solid.PowerManagement",
        "/org/kde/Solid/PowerManagement",
        "reparseConfiguration",
        Duration::from_secs(5),
    ))
    .unwrap_or_else(|error| log::info!("KDE reads its new timer at its next session: {error}"));
    Ok(())
}

/// The value after `--`: `-1` is otherwise taken for an option, and the whole call refused.
fn write_args(value: &str) -> Vec<&str> {
    TIMER.into_iter().chain(["--", value]).collect()
}

/// The desktop's timer starts again. Lights no screen that is already dark.
pub fn tell_somebody_is_there(limit: Duration) -> Result<()> {
    zbus::block_on(session_call(
        "org.freedesktop.ScreenSaver",
        "/org/freedesktop/ScreenSaver",
        "SimulateUserActivity",
        limit,
    ))
    .map_err(Error::other)
}

/// Calls a method without arguments. The interface has the name of the program that owns it.
async fn session_call(name: &str, path: &str, method: &str, limit: Duration) -> zbus::Result<()> {
    let given = env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|address| !address.is_empty());
    let address = given.unwrap_or_else(|| format!("unix:path={}", runtime_folder().join("bus").display()));
    let connection =
        zbus::connection::Builder::address(address.as_str()).method_timeout(limit).build().await?;
    connection.call_method(Some(name), path, Some(name), method, &()).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R22
    #[test]
    fn the_value_comes_after_a_separator() {
        assert_eq!(write_args(NEVER)[6..], ["--key", "TurnOffDisplayIdleTimeoutSec", "--", "-1"]);
    }

    #[test]
    fn a_note_without_our_value_writes_nothing() {
        assert!(write_timer(&IdleTimers(json!({"windows_timeouts": {"display_ac": 600}}))).is_err());
    }
}
