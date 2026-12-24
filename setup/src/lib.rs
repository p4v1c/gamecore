//! The installer: install, update, uninstall, addons, and the wizard that a pad drives.
//!
//! What differs between the systems is in `linux/` and `windows/`, behind `system::SystemSetup`.

pub mod addons;
pub mod archive;
pub mod cli;
pub mod command;
pub mod conf;
pub mod copy;
pub mod download;
pub mod engine;
pub mod environment;
pub mod former;
pub mod lock;
pub mod move_data;
pub mod record;
pub mod release;
pub mod secret;
pub mod server;
pub mod settings;
pub mod signature;
pub mod steps;
pub mod system;
pub mod update;
pub mod wizard;

#[cfg(any(test, feature = "fake"))]
pub mod fake;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;
