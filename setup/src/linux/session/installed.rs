//! What this account may know of the install: the unit of the interface, which root wrote.

use std::{fs, path::PathBuf};

use anyhow::{Context, Result};

pub const UNIT: &str = "/etc/systemd/user/gamecore-ui.service";

#[derive(Debug, PartialEq, Eq)]
pub struct Installed {
    pub data: PathBuf,
    pub port: u16,
    pub is_console: bool,
}

pub fn find() -> Result<Installed> {
    let text = fs::read_to_string(UNIT).context("GameCore is not installed on this PC")?;
    parse(&text).context("the unit of the interface is not whole: sudo gamecore-setup install")
}

fn parse(text: &str) -> Option<Installed> {
    let value = |name: &str| {
        text.lines().find_map(|line| line.strip_prefix("Environment=")?.strip_prefix(name)?.strip_prefix('='))
    };
    Some(Installed {
        data: PathBuf::from(value("GAMECORE_DATA")?),
        port: value("GAMECORE_BACKEND_PORT")?.parse().ok()?,
        is_console: value("GAMECORE_CONSOLE_MODE")? == "1",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{file_steps::text, pc::fill, testing::settings};

    #[test]
    fn the_session_finds_the_folder_and_the_port_in_the_unit() {
        let settings = settings(std::path::Path::new("/x"));
        let unit = fill(text!("gamecore-ui.service"), &settings).unwrap();
        assert_eq!(parse(&unit), Some(Installed { data: "/x/data".into(), port: 8765, is_console: true }));
        assert_eq!(parse("[Unit]\n"), None);
    }
}
