//! Windows: ports. Not written yet: every answer is "unavailable".

use std::path::{Path, PathBuf};

use crate::{EnvChange, Error, HeldScript, PortCommand, PortPermission, Ports, Result};

#[derive(Default)]
pub struct WindowsPorts;

impl Ports for WindowsPorts {
    fn suffix(&self) -> &'static str {
        ".cmd"
    }

    fn needs_permission(&self, file: &Path) -> bool {
        file.extension()
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("cmd") || suffix.eq_ignore_ascii_case("lnk"))
    }

    fn permission(&self, _script: &Path) -> Result<PortPermission> {
        Err(Error::Unavailable)
    }

    fn hold(&self, _script: &Path) -> Result<HeldScript> {
        Err(Error::Unavailable)
    }

    fn comment<'a>(&self, _line: &'a str) -> Option<&'a str> {
        None
    }

    fn expand(&self, written: &str, _script: &Path, _home: &Path) -> PathBuf {
        PathBuf::from(written)
    }

    fn command(&self, script: &Path, _saves: Option<&Path>) -> PortCommand {
        PortCommand { program: script.to_owned(), args: Vec::new(), env: EnvChange::default() }
    }
}
