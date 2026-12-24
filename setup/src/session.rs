//! `gamecore-session`: what the sign-in of a console starts.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    return setup::linux::session(&arguments);
    #[cfg(windows)]
    return setup::windows::session(&arguments);
}
