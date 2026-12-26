//! Installing, updating and removing the programs of the packs, one at a time, with what is needed to undo
//! an interrupted one. Spec 07 §1.6, §1.12.

pub mod archive;
pub mod builds;
mod commands;
mod emu;
mod glob;
mod parts;
mod privileged;
mod programs;
mod queue;
mod routes;
mod store;
pub mod web;

use std::process::ExitCode;

use crate::{
    App,
    foundation::{PackId, errors::Result, paths::Paths},
    packs::{self, Pack},
};

pub use programs::install_cpp_runtime;
pub use routes::routes;
pub use web::page;

#[derive(Default)]
pub struct State {
    queue: queue::Queue,
    #[cfg(any(test, feature = "fake"))]
    pub web: web::Pretended,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramState {
    /// For RetroArch: with the core of this console.
    Installed,
    Missing,
    /// The pack installs nothing: it is always there, or runs native ports only.
    NothingToInstall,
    /// The system could not tell. Never treat it as `Missing`.
    Unknown,
}

/// Blocks.
pub fn program_state(app: &App, pack: &PackId) -> ProgramState {
    packs::pack(app, pack).map_or(ProgramState::Unknown, |pack| state_of(app, &pack))
}

fn state_of(app: &App, pack: &std::sync::Arc<Pack>) -> ProgramState {
    let pack = commands::with_program_of(app, pack);
    match programs::Program::of(app, &pack) {
        Ok(program) => program.state(app),
        Err(_) => ProgramState::Unknown,
    }
}

/// The version of the program of this pack. `None`: there is none, or it tells none. Blocks.
pub fn installed_version(app: &App, pack: &std::sync::Arc<Pack>) -> Option<String> {
    let pack = commands::with_program_of(app, pack);
    let version = programs::Program::of(app, &pack).ok()?.version(app);
    (!version.is_empty()).then_some(version)
}

/// Finishes or undoes an install the power cut interrupted. Blocks; called once, beside the server.
///
/// A console that lost its power in the middle of an update does not wait for the next install to get its
/// emulator back.
pub fn recover(app: &App) -> Result<()> {
    let root = app.paths.emulators();
    if !store::is_unfinished(&root) {
        return Ok(());
    }
    store::Store::open(&root).map(|_| ())
}

/// The Linux edition in Python kept its AppImages in `bin/` of the program folder, which the update replaced:
/// they are taken from the version before, so that the player installs nothing again. Blocks.
pub fn bring_former_programs(app: &App) -> Result<()> {
    let former = app.paths.roots().root.join(".update/previous/bin");
    if !former.is_dir() {
        return Ok(());
    }
    for listed in packs::every_pack(app)? {
        let Some(packs::Install::GithubAsset { dest, .. }) = &listed.pack.install else { continue };
        let place = app.paths.emulators().join(dest);
        let Some(file) = place.file_name().map(|name| former.join(name)).filter(|file| file.is_file()) else {
            continue;
        };
        if place.exists() {
            continue;
        }
        if let Some(folder) = place.parent() {
            std::fs::create_dir_all(folder)?;
        }
        platform::files::copy_file(&file, &place)?;
        log::info!("{}: its program was brought from the version before", listed.pack.id);
    }
    Ok(())
}

/// `gamecore emu <list, install, remove, update, reconfigure, verify>`, called `gamecore-emu` by people.
pub fn emu_command(args: &[String]) -> ExitCode {
    emu::command(args)
}

#[cfg(test)]
pub mod testing {
    pub use super::archive::tests::zip_of;

    /// The internet of this PC.
    pub fn web(app: &super::App) -> &super::web::Pretended {
        &app.emulators.web
    }

    /// The program of a pack, as if somebody had installed it.
    pub fn pretend_installed(app: &super::App, id: &super::PackId) {
        let pack = super::packs::pack(app, id).unwrap();
        match super::programs::Program::of(app, &pack).unwrap() {
            super::programs::Program::Nothing => {}
            super::programs::Program::System(source) => {
                app.machine.packages.install(&source, &mut |_| {}).unwrap();
            }
            super::programs::Program::Archives { parts, .. } => {
                for part in parts {
                    let file = app.paths.emulators().join(part.dir).join(part.entry);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    platform::files::write_atomically(&file, b"").unwrap();
                }
            }
        }
    }
}
