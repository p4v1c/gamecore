//! The steps that are the same on both systems. `linux/` and `windows/` put their own around them.

mod addons;
mod bios_folder;
mod data_folder;
mod emulators;
mod media_index;
mod program_files;
mod web_password;

use std::{path::PathBuf, process::Command, sync::Arc};

use anyhow::Result;

pub use emulators::catalogue;
pub use program_files::{PROGRAM_FILES, copy_tree};
pub use web_password::VARIABLE as PASSWORD_VARIABLE;

use crate::{
    command::command,
    release,
    settings::Settings,
    system::{Step, SystemSetup},
};

/// Each once, for `SystemSetup::steps` to put in its order.
pub struct Common {
    /// First of those that need GameCore.
    pub program_files: Box<dyn Step>,
    pub data_folder: Box<dyn Step>,
    pub bios_folder: Box<dyn Step>,
    /// The four below run `gamecore` in the player's account, which must be able to write in the data folder.
    pub web_password: Box<dyn Step>,
    pub emulators: Box<dyn Step>,
    pub addons: Box<dyn Step>,
    pub media_index: Box<dyn Step>,
}

pub fn common(system: &Arc<dyn SystemSetup>, release: Option<PathBuf>) -> Common {
    Common {
        program_files: Box::new(program_files::ProgramFiles { system: system.clone(), release }),
        data_folder: Box::new(data_folder::DataFolder { system: system.clone() }),
        bios_folder: Box::new(bios_folder::BiosFolder { system: system.clone() }),
        web_password: Box::new(web_password::WebPassword { system: system.clone() }),
        emulators: Box::new(emulators::Emulators { system: system.clone() }),
        addons: Box::new(addons::Addons { system: system.clone() }),
        media_index: Box::new(media_index::MediaIndex { system: system.clone() }),
    }
}

/// `gamecore <arguments>` of the installed version, in the player's account.
fn gamecore(system: &dyn SystemSetup, settings: &Settings, arguments: &[&str]) -> Result<Command> {
    let mut command = command(&settings.root.join(release::program(system.facts().os, "gamecore")))?;
    command
        .args(arguments)
        .env("GAMECORE_PATH", &settings.root)
        .env("GAMECORE_DATA", &settings.data)
        .env("GAMECORE_BACKEND_PORT", settings.port.to_string());
    Ok(system.as_player(settings, command))
}

#[cfg(test)]
mod tests;
