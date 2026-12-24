//! Programs installed by the system's own tools, and the few steps that need root. Spec 07 §1.6, §5.
//! Windows has none: archives and receipts are common code of the backend.

use crate::Result;

/// The verbs of `gamecore-helper` a pack may ask for. The helper reads the pack in its own copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivilegedAction {
    InstallPackages,
    RemovePackages,
    WriteUdevRule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageSource {
    /// Any of these ids will do, in this order.
    Flatpak {
        app_ids: Vec<String>,
        overrides: Vec<String>,
    },
    Pacman {
        packages: Vec<String>,
    },
}

pub trait Packages: Send + Sync {
    /// `None`: the system could not tell, which is not "absent".
    fn is_installed(&self, source: &PackageSource) -> Option<bool>;
    fn version(&self, source: &PackageSource) -> Option<String>;
    /// `line` gets the tool's output as it comes. Flatpak overrides are applied even when already installed.
    fn install_app(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()>;
    fn remove_app(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()>;
    fn run_privileged(&self, action: PrivilegedAction, pack: &str, line: &mut dyn FnMut(&str)) -> Result<()>;
    /// Starts the player's own service units, already written in their folder.
    fn start_services(&self, units: &[String]) -> Result<()>;
}
