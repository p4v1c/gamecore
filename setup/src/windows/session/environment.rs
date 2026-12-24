//! `session.env`, as the supervisor uses it.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::windows::{
    state_dir,
    steps::session_env::{self, Values},
};

const DEFAULT_PORT: &str = "8765";

pub struct Environment {
    pub root: PathBuf,
    pub data: PathBuf,
    pub port: u16,
    values: Values,
}

impl Environment {
    pub fn read() -> Result<Self> {
        Self::of(session_env::read(&state_dir())?)
    }

    fn of(values: Values) -> Result<Self> {
        let value = |name: &str| values.get(name).filter(|value| !value.is_empty());
        let folder =
            |name| value(name).map(PathBuf::from).with_context(|| format!("session.env has no {name}"));
        let port = value("GAMECORE_BACKEND_PORT").map_or(DEFAULT_PORT, String::as_str);
        Ok(Self {
            root: folder("GAMECORE_PATH")?,
            data: folder("GAMECORE_DATA")?,
            port: port.parse().with_context(|| format!("GAMECORE_BACKEND_PORT is '{port}'"))?,
            values,
        })
    }

    /// `false`: an application on somebody's PC, which ends when it is closed.
    pub fn is_console(&self) -> bool {
        self.values.get("GAMECORE_CONSOLE_MODE").map(String::as_str) != Some("0")
    }

    pub fn logs(&self) -> PathBuf {
        self.data.join(r"logs\session")
    }

    pub fn server(&self) -> impl Iterator<Item = (&String, &String)> {
        self.values.iter()
    }

    /// The interface has the player's rights only, and needs no key of an account.
    pub fn interface(&self) -> Vec<(String, String)> {
        let plain = self.values.iter().filter(|(name, _)| name.starts_with("GAMECORE_"));
        let mut values: Vec<_> = plain.map(|(name, value)| (name.clone(), value.clone())).collect();
        // Unset, the shell is a checkout run by hand, and starts a server of its own.
        values.push(("GAMECORE_MANAGED".to_owned(), "1".to_owned()));
        values
    }

    pub fn program(&self, name: &str) -> PathBuf {
        self.root.join(Path::new(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Result<Environment> {
        Environment::of(session_env::parse(text))
    }

    #[test]
    fn the_file_of_the_python_edition_starts_this_one() {
        let found = of("GAMECORE_PATH=C:\\G\nGAMECORE_DATA=D:\\Games\nTHEGAMESDB_API_KEY=secret\n").unwrap();
        assert!(found.is_console());
        assert_eq!((found.port, found.logs()), (8765, PathBuf::from(r"D:\Games\logs\session")));
        assert!(found.interface().iter().all(|(_, value)| value != "secret"));
        assert!(found.server().any(|(_, value)| value == "secret"));
        assert!(
            !of("GAMECORE_PATH=C:\\G\nGAMECORE_DATA=D:\\G2\nGAMECORE_CONSOLE_MODE=0").unwrap().is_console()
        );
    }

    #[test]
    fn a_file_that_says_no_folder_starts_nothing() {
        assert!(of("GAMECORE_PATH=C:\\G\nGAMECORE_DATA=\n").is_err());
        assert!(of("GAMECORE_PATH=C:\\G\nGAMECORE_DATA=D:\\G2\nGAMECORE_BACKEND_PORT=x").is_err());
    }
}
