//! Installs in memory. Nothing is installed at the start.

use std::sync::{Arc, Mutex};

use super::controls::{Controls, lock};
use crate::{PackageSource, Packages, PrivilegedAction, Result};

pub struct FakePackages {
    controls: Arc<Controls>,
    installed: Mutex<Vec<PackageSource>>,
}

impl FakePackages {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone(), installed: Mutex::default() }
    }
}

impl Packages for FakePackages {
    fn is_installed(&self, source: &PackageSource) -> Option<bool> {
        self.controls.check("packages").ok()?;
        Some(lock(&self.installed).contains(source))
    }

    fn version(&self, source: &PackageSource) -> Option<String> {
        self.is_installed(source)?.then(|| "1.0".to_owned())
    }

    fn install_app(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("install {source:?}"))?;
        line("Installing a fake program");
        lock(&self.installed).push(source.clone());
        Ok(())
    }

    fn remove_app(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("remove {source:?}"))?;
        line("Removing a fake program");
        lock(&self.installed).retain(|installed| installed != source);
        Ok(())
    }

    fn run_privileged(&self, action: PrivilegedAction, pack: &str, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("{action:?} {pack}"))?;
        line("Done by the fake helper");
        Ok(())
    }

    fn start_services(&self, units: &[String]) -> Result<()> {
        self.controls.act("packages", format!("start {}", units.join(" ")))
    }
}
