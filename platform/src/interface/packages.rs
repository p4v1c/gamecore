//! Programs installed by the system's own tools, and the few steps that need its administrator. Spec 07
//! §1.6, §5. Archives and their receipts are common code of the backend.

use std::path::Path;

use crate::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageSource {
    /// Any of these ids will do, in this order.
    Flatpak { app_ids: Vec<String>, overrides: Vec<String> },
    /// Installed by `gamecore-helper`, which reads `pack` in its own copy: `packages` is only looked for.
    Pacman { pack: String, packages: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackRight {
    /// The rules of its USB devices.
    Usb,
    /// Its `hostAccess`.
    Host,
}

pub trait Packages: Send + Sync {
    /// `None`: the system could not tell, which is not "absent".
    fn is_installed(&self, source: &PackageSource) -> Option<bool>;
    fn version(&self, source: &PackageSource) -> Option<String>;
    /// `line` gets the tool's output as it comes. What is there already is left alone, and its Flatpak
    /// overrides are written again.
    fn install(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()>;
    /// To the newest version the system offers. Nothing for a package: those go with the system.
    fn update(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()>;
    fn remove(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()>;
    /// Gives a pack a right of the PC, or takes it back. `gamecore-helper` reads in its own copy what it is.
    fn set_right(
        &self,
        pack: &str,
        right: PackRight,
        is_given: bool,
        line: &mut dyn FnMut(&str),
    ) -> Result<()>;
    /// Microsoft's C++ runtime. `None`: this system needs none.
    fn cpp_runtime(&self) -> Option<CppRuntime>;
    /// Runs Microsoft's installer. True: the PC wants a restart.
    fn install_cpp_runtime(&self, installer: &Path) -> Result<bool>;
    /// Lets a file we wrote be started. Windows asks for nothing.
    fn allow_running(&self, file: &Path) -> Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CppRuntime {
    /// (major, minor); (0, 0) when it is not there.
    pub version: (u32, u32),
    /// `false`: Windows would ask for permission in a window no pad can answer.
    pub can_install: bool,
}
