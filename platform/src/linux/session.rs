//! The player's session, as the programs we ask need it. The server is a system unit: systemd gives it
//! neither variable.

use std::{env, process::Command};

pub fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    let user = rustix::process::getuid().as_raw();
    let is_unset = |name| env::var_os(name).is_none_or(|value| value.is_empty());
    if is_unset("XDG_RUNTIME_DIR") {
        command.env("XDG_RUNTIME_DIR", format!("/run/user/{user}"));
    }
    if is_unset("DBUS_SESSION_BUS_ADDRESS") {
        command.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path=/run/user/{user}/bus"));
    }
    // Their answers are read, so they must be in one language.
    command.env("LC_ALL", "C.UTF-8");
    command
}
