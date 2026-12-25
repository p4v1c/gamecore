//! Linux has no such installer: its programs come by the tools of `packages.rs`.

use std::{ffi::OsString, path::Path, time::Duration};

use crate::{Error, Hive, Installers, Result};

#[derive(Default)]
pub struct LinuxInstallers;

impl Installers for LinuxInstallers {
    fn keys(&self, _hive: Hive, _key: &str) -> Result<Vec<String>> {
        Err(Error::Unavailable)
    }

    fn value(&self, _hive: Hive, _key: &str, _name: &str) -> Option<String> {
        None
    }

    fn forget_value(&self, _hive: Hive, _key: &str, _name: &str) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn forget_key(&self, _hive: Hive, _key: &str) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn signer(&self, _program: &Path) -> Result<Option<String>> {
        Err(Error::Unavailable)
    }

    fn run(&self, _installer: &Path, _args: &[OsString], _limit: Duration) -> Result<i32> {
        Err(Error::Unavailable)
    }

    fn run_unseen(
        &self,
        _program: &Path,
        _args: &str,
        _is_done: &mut dyn FnMut() -> bool,
        _limit: Duration,
    ) -> Result<bool> {
        Err(Error::Unavailable)
    }
}
