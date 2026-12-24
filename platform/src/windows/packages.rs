//! Windows: packages. Not written yet: every answer is "unavailable".

use crate::{Error, PackageSource, Packages, PrivilegedAction, Result};

#[derive(Default)]
pub struct WindowsPackages;

impl Packages for WindowsPackages {
    fn is_installed(&self, _source: &PackageSource) -> Option<bool> {
        None
    }

    fn version(&self, _source: &PackageSource) -> Option<String> {
        None
    }

    fn install_app(&self, _source: &PackageSource, _line: &mut dyn FnMut(&str)) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn remove_app(&self, _source: &PackageSource, _line: &mut dyn FnMut(&str)) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn run_privileged(
        &self,
        _action: PrivilegedAction,
        _pack: &str,
        _line: &mut dyn FnMut(&str),
    ) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn start_services(&self, _units: &[String]) -> Result<()> {
        Err(Error::Unavailable)
    }
}
