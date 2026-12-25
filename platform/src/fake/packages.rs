//! Installs in memory. Nothing is installed at the start.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use super::controls::{Controls, lock};
use crate::{CppRuntime, PackRight, PackageSource, Packages, Result};

pub struct FakePackages {
    controls: Arc<Controls>,
    /// The programs, each by its names: how one is installed does not make it another.
    installed: Mutex<Vec<Vec<String>>>,
}

impl FakePackages {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone(), installed: Mutex::default() }
    }
}

fn names(source: &PackageSource) -> Vec<String> {
    match source {
        PackageSource::Flatpak { app_ids, .. } => app_ids.clone(),
        PackageSource::Pacman { packages, .. } => packages.clone(),
    }
}

impl Packages for FakePackages {
    fn is_installed(&self, source: &PackageSource) -> Option<bool> {
        self.controls.check("packages").ok()?;
        Some(lock(&self.installed).contains(&names(source)))
    }

    fn version(&self, source: &PackageSource) -> Option<String> {
        self.is_installed(source)?.then(|| "1.0".to_owned())
    }

    fn install(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("install {source:?}"))?;
        // A PC without a network still knows what it has.
        self.controls.check("installs")?;
        line("Installing a fake program");
        lock(&self.installed).push(names(source));
        Ok(())
    }

    fn update(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("update {source:?}"))?;
        line("Nothing to do.");
        Ok(())
    }

    fn remove(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.controls.act("packages", format!("remove {source:?}"))?;
        line("Removing a fake program");
        lock(&self.installed).retain(|installed| *installed != names(source));
        Ok(())
    }

    fn set_right(
        &self,
        pack: &str,
        right: PackRight,
        is_given: bool,
        line: &mut dyn FnMut(&str),
    ) -> Result<()> {
        let verb = if is_given { "give" } else { "take back" };
        self.controls.act("packages", format!("{verb} {right:?} of {pack}"))?;
        line("Done by the fake helper");
        Ok(())
    }

    fn cpp_runtime(&self) -> Option<CppRuntime> {
        None
    }

    fn install_cpp_runtime(&self, _installer: &Path) -> Result<bool> {
        self.controls.act("packages", "install the C++ runtime")?;
        Ok(false)
    }

    fn allow_running(&self, file: &Path) -> Result<()> {
        let name = file.file_name().unwrap_or_default().display();
        self.controls.act("packages", format!("allow running {name}"))
    }
}
