//! The program of one pack: whether it is there, getting it, bringing its newest version, taking it away.
//!
//! An error is the reason alone: the caller names the pack.

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::PackageSource;

use super::{
    ProgramState, archive,
    builds::{Build, shown},
    parts::{Part, parts_of},
    store::{self, Store},
    web::{self, Expected},
};
use crate::{
    App,
    foundation::{Error, errors::Result},
    packs::{Install, Pack},
};

/// Microsoft's C++ runtime for the emulators of Windows. To renew it, follow
/// https://aka.ms/vc14/vc_redist.x64.exe to where it leads.
const CPP_VERSION: (u32, u32) = (14, 52);
const CPP_SHA256: &str = "7aca0477c32519e54d888102ecf02495c8c05f83d61858a73bf75958ddc29835";
const CPP_URL: &str = "https://download.visualstudio.microsoft.com/download/pr/\
    c5d455ba-0384-409f-a5c4-c8faba4b0205/7ACA0477C32519E54D888102ECF02495C8C05F83D61858A73BF75958DDC29835/\
    VC_redist.x64.exe";
const CPP_SIZE: u64 = 18_863_152;

/// What a step did, in one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub message: String,
    /// `false`: nothing had to change.
    pub is_new: bool,
}

impl Done {
    fn new(message: String) -> Self {
        Self { message, is_new: true }
    }

    fn already(message: String) -> Self {
        Self { message, is_new: false }
    }
}

/// How the program of a pack gets on this PC.
pub enum Program<'a> {
    /// The pack installs nothing.
    Nothing,
    /// By the system's own tools.
    System(PackageSource),
    Archives {
        parts: Vec<Part>,
        install: &'a Install,
    },
}

impl<'a> Program<'a> {
    pub fn of(app: &App, pack: &'a Pack) -> Result<Self> {
        let Some(install) = &pack.install else { return Ok(Self::Nothing) };
        if let Some(parts) = parts_of(install)? {
            return Ok(Self::Archives { parts, install });
        }
        Ok(Self::System(match install {
            Install::Flatpak { app_ids } => {
                PackageSource::Flatpak { app_ids: app_ids.clone(), overrides: overrides(app, pack) }
            }
            Install::Pacman { packages } => system_packages(pack, packages),
            _ => return Err(Error::conflict("this version of GameCore cannot install it")),
        }))
    }

    /// Two packs with the same answer share their program.
    pub fn names(&self) -> Vec<String> {
        match self {
            Self::Nothing => Vec::new(),
            Self::System(PackageSource::Flatpak { app_ids, .. }) => app_ids.clone(),
            Self::System(PackageSource::Pacman { packages, .. }) => packages.clone(),
            Self::Archives { parts, .. } => parts.iter().map(|part| part.name.clone()).collect(),
        }
    }

    pub fn state(&self, app: &App) -> ProgramState {
        let is_there = match self {
            Self::Nothing => return ProgramState::NothingToInstall,
            Self::System(source) => app.machine.packages.is_installed(source),
            Self::Archives { parts, .. } => {
                Some(parts.iter().all(|part| part.is_present(&app.paths.emulators())))
            }
        };
        match is_there {
            Some(true) => ProgramState::Installed,
            Some(false) => ProgramState::Missing,
            None => ProgramState::Unknown,
        }
    }

    /// Empty when there is none, or when it tells none.
    pub fn version(&self, app: &App) -> String {
        let version = match self {
            Self::Nothing => None,
            Self::System(source) => app.machine.packages.version(source),
            Self::Archives { parts, .. } => parts
                .last()
                .and_then(|part| store::read_receipt(&app.paths.emulators(), &part.name).ok().flatten())
                .map(|receipt| receipt.version),
        };
        version.unwrap_or_default()
    }

    pub fn missing_files(&self, app: &App) -> Result<Vec<PathBuf>> {
        let Self::Archives { parts, .. } = self else { return Ok(Vec::new()) };
        let mut missing = Vec::new();
        for part in parts {
            missing.extend(part.missing_files(&app.paths.emulators())?);
        }
        Ok(missing)
    }
}

/// Puts the program on this PC. One that is there, whole, is left as it is.
pub fn install(app: &App, store: &Store, pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<Done> {
    let id = &pack.id;
    match Program::of(app, pack)? {
        Program::Nothing => Ok(Done::already(format!("{id}: nothing to install"))),
        Program::System(source) => install_package(app, store, pack, &source, say),
        Program::Archives { parts, install } => {
            // Before the download: an install that cannot end should not begin with 200 MB.
            prepare(app, store, pack, install, say)?;
            let mut newest = None;
            for part in &parts {
                if !part.missing_files(store.root())?.is_empty() {
                    newest = Some(part.put(app, store, part.source.resolve(app)?, say)?);
                }
            }
            mark_portable(store, install)?;
            Ok(match newest {
                None => Done::already(format!("{id} is already there")),
                Some(build) => Done::new(format!("{id} {} installed", build.shown())),
            })
        }
    }
}

/// Brings the newest build of a program that is there; the player's files stay. With `is_check`, only says
/// what there is.
pub fn update(app: &App, store: Option<&Store>, pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<Done> {
    let id = &pack.id;
    let program = Program::of(app, pack)?;
    match program.state(app) {
        ProgramState::NothingToInstall => return Ok(Done::already(format!("{id}: nothing to update"))),
        ProgramState::Missing => return Ok(Done::already(format!("{id} is not installed"))),
        ProgramState::Installed | ProgramState::Unknown => {}
    }
    let (parts, install) = match program {
        Program::Archives { parts, install } => (parts, install),
        Program::System(source @ PackageSource::Flatpak { .. }) if store.is_some() => {
            let before = app.machine.packages.version(&source);
            app.machine.packages.update(&source, say).map_err(refused)?;
            let after = app.machine.packages.version(&source);
            return Ok(if before == after {
                Done::already(format!("{id} is up to date"))
            } else {
                let text = |version: Option<String>| version.unwrap_or_else(|| "?".into());
                Done::new(format!("{id} {} -> {}", text(before), text(after)))
            });
        }
        Program::System(PackageSource::Flatpak { .. }) => {
            let message = format!("{id}: Flatpak only tells its newest version when it updates");
            return Ok(Done::already(message));
        }
        _ => return Ok(Done::already(format!("{id} is updated with the system"))),
    };
    let mut newer: Vec<(&Part, Build)> = Vec::new();
    let mut lines = Vec::new();
    for part in &parts {
        let had = store::read_receipt(&app.paths.emulators(), &part.name)?.unwrap_or_default();
        let build = part.source.resolve(app)?;
        if had.source_id != build.source_id {
            lines.push(format!(
                "{} {} -> {}",
                part.label,
                shown(&had.version, &had.source_id),
                build.shown()
            ));
            newer.push((part, build));
        }
    }
    if newer.is_empty() {
        return Ok(Done::already(format!("{id} is up to date")));
    }
    if let Some(store) = store {
        prepare(app, store, pack, install, say)?;
        for (part, build) in newer {
            part.put(app, store, build, say)?;
        }
        mark_portable(store, install)?;
    }
    Ok(Done::new(lines.join(", ")))
}

/// Deletes the program; saves and settings stay in its folder. What one of `others`, the packs that stay,
/// runs on is kept.
pub fn remove(
    app: &App,
    store: &Store,
    pack: &Pack,
    others: &[&Pack],
    say: &mut dyn FnMut(&str),
) -> Result<Done> {
    let id = &pack.id;
    let mut needed = Vec::new();
    for other in others {
        // One that cannot be read must not cost the program of another.
        needed.extend(Program::of(app, other)?.names());
    }
    let kept = || Done::already(format!("{id}: other systems need its program"));
    match Program::of(app, pack)? {
        Program::Nothing => Ok(Done::already(format!("{id}: no program to delete"))),
        Program::System(source) => {
            // The helper removes by the pack: RetroArch goes with the last of its cores.
            let names = Program::System(source.clone()).names();
            if names.iter().any(|name| needed.contains(name)) {
                return Ok(kept());
            }
            if app.machine.packages.is_installed(&source) == Some(false) {
                return Ok(Done::already(format!("{id}: no program to delete")));
            }
            app.machine.packages.remove(&source, say).map_err(refused)?;
            if let PackageSource::Flatpak { app_ids, .. } = &source {
                store.forget_app(app_ids)?;
            }
            Ok(Done::new(format!("{id}: its program is deleted")))
        }
        Program::Archives { parts, .. } => {
            let own: Vec<&Part> = parts.iter().filter(|part| !needed.contains(&part.name)).collect();
            if own.is_empty() {
                return Ok(kept());
            }
            let mut count = 0;
            for part in own.iter().rev() {
                count += store.remove(&part.name, &part.dir)?;
            }
            Ok(Done { message: format!("{id}: {count} files deleted"), is_new: count > 0 })
        }
    }
}

fn install_package(
    app: &App,
    store: &Store,
    pack: &Pack,
    source: &PackageSource,
    say: &mut dyn FnMut(&str),
) -> Result<Done> {
    let packages = &app.machine.packages;
    let before = packages.is_installed(source);
    if before.is_none() {
        return Err(Error::conflict("the system could not say what is installed"));
    }
    let is_there = before == Some(true);
    if let PackageSource::Flatpak { app_ids, .. } = source {
        if !is_there {
            // Written first: what a cut install leaves is ours too.
            store.remember_app(app_ids)?;
        }
        // Also for one that is there: its sandbox may not know where the games are.
        if let Err(error) = packages.install(source, say) {
            // One the player installs himself later is not ours.
            if !is_there && packages.is_installed(source) == Some(false) {
                store.forget_app(app_ids)?;
            }
            return Err(refused(error));
        }
        // Its settings go to the folder of the id that was chosen, which `packs` asks about.
        let _ = app.machine.programs.installed_app(app_ids);
    } else if !is_there {
        packages.install(source, say).map_err(refused)?;
    }
    if pack.usb.iter().any(|device| device.udev_rule.is_some())
        && let Err(error) = packages.write_usb_rules(pack.id.as_str(), say)
    {
        say(&format!("its USB accessories may not answer: {error}"));
    }
    if is_there {
        return Ok(Done::already(format!("{} is already there", pack.id)));
    }
    if packages.is_installed(source) == Some(false) {
        return Err(Error::conflict("it is not there after the install"));
    }
    let version = packages.version(source).map(|version| format!(" {version}")).unwrap_or_default();
    Ok(Done::new(format!("{}{version} installed", pack.id)))
}

/// What the program needs that is not in its archive.
fn prepare(
    app: &App,
    store: &Store,
    pack: &Pack,
    install: &Install,
    say: &mut dyn FnMut(&str),
) -> Result<()> {
    match install {
        Install::GithubArchive { requires, .. } if !requires.is_empty() => {
            let source = system_packages(pack, requires);
            if app.machine.packages.is_installed(&source) != Some(true) {
                app.machine.packages.install(&source, say).map_err(refused)?;
            }
        }
        Install::Github { program, .. } | Install::Url { program, .. } => {
            for runtime in &program.runtimes {
                if runtime != "vcredist-x64" {
                    return Err(Error::conflict(format!("unknown runtime {runtime}")));
                }
                install_cpp_runtime(app, &store.downloads(), say)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Nothing on a system that has none, and when this version or a newer one is there. Blocks.
pub fn install_cpp_runtime(app: &App, downloads: &Path, say: &mut dyn FnMut(&str)) -> Result<()> {
    let Some(present) = app.machine.packages.cpp_runtime() else { return Ok(()) };
    if present.version >= CPP_VERSION {
        return Ok(());
    }
    if !present.can_install {
        return Err(Error::conflict(
            "the Visual C++ runtime is missing, and installing it needs an administrator prompt",
        ));
    }
    fs::create_dir_all(downloads)?;
    archive::need_room(downloads, CPP_SIZE)?;
    let setup = downloads.join("VC_redist.x64.exe");
    web::download(app, CPP_URL, &setup, Expected { sha256: Some(CPP_SHA256), magic: None }, say)?;
    say("installing the Visual C++ runtime");
    let done = app.machine.packages.install_cpp_runtime(&setup);
    let _ = fs::remove_file(&setup);
    let wants_restart = done.map_err(|error| {
        Error::conflict(format!("the Visual C++ runtime could not be installed: {error}"))
    })?;
    if wants_restart {
        say("the Visual C++ runtime wants the PC restarted");
    }
    Ok(())
}

/// What makes an emulator keep its files beside itself instead of in the Windows profile.
fn mark_portable(store: &Store, install: &Install) -> Result<()> {
    let (Install::Github { program, .. } | Install::Url { program, .. }) = install else { return Ok(()) };
    let Some(marker) = &program.portable else { return Ok(()) };
    let path = store.root().join(&program.dir).join(archive::safe_path(marker)?);
    if path.exists() {
        return Ok(());
    }
    if marker.ends_with('/') {
        fs::create_dir_all(path)?;
    } else {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        platform::files::write_atomically(&path, b"")?;
    }
    Ok(())
}

fn system_packages(pack: &Pack, packages: &[String]) -> PackageSource {
    PackageSource::Pacman { pack: pack.id.as_str().to_owned(), packages: packages.to_vec() }
}

/// What a Flatpak may reach. A list of real paths: without the player's folder it starts, and says that the
/// game is missing.
fn overrides(app: &App, pack: &Pack) -> Vec<String> {
    let Some(sandbox) = &pack.sandbox else {
        let roots = app.paths.roots();
        let mut folders = vec![&roots.root];
        if roots.data != roots.root {
            folders.push(&roots.data);
        }
        let folders = folders.into_iter().map(|folder| format!("--filesystem={}", folder.display()));
        return folders.chain(["--device=all".into(), "--socket=x11".into()]).collect();
    };
    let flags = |name: &str, values: &[String]| {
        values.iter().map(|value| format!("--{name}={value}")).collect::<Vec<_>>()
    };
    [
        flags("filesystem", &sandbox.filesystem),
        flags("device", &sandbox.device),
        flags("socket", &sandbox.socket),
    ]
    .concat()
}

fn refused(error: platform::Error) -> Error {
    Error::conflict(match error {
        platform::Error::Unavailable => "the tool that installs it is not on this PC".to_owned(),
        platform::Error::TimedOut => "it did not answer any more, so it was stopped".to_owned(),
        error => error.to_string(),
    })
}

#[cfg(test)]
mod tests;
