//! The settings a pack brings for its emulator. Spec 07 §1.7.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

use platform::{Os, files};
use regex::Regex;

use super::{
    Pack, backup, launcher_here, loader::Found, owner, pack::is_run_by_the_system, places, settings_alone,
};
use crate::{
    App,
    foundation::{Error, PackId, errors::Result},
};

const BACKUP: &str = "bak-preinstall";
/// What an install by an older version left half written.
const FORMER_STAGED: &str = "gamecore-staged";
/// Copied as they are. A file that is no text is, too.
pub(super) const BINARY: [&str; 7] = ["bin", "dat", "db", "jpeg", "jpg", "png", "sqlite3"];

/// Which settings files of the pack's seed are already there, relative to the emulator's folder. Asked before
/// the program is installed: those are the player's, and `write_seed` leaves them alone. Blocks.
pub fn seed_files_present(app: &App, pack: &PackId) -> Result<Vec<PathBuf>> {
    let Some((found, folder)) = seeded(app, pack)? else { return Ok(Vec::new()) };
    let files = files_of(&found.folder, app.machine.capabilities.system)?;
    Ok(files.into_iter().map(|file| file.name).filter(|name| folder.join(name).is_file()).collect())
}

/// Writes the settings of the pack that owns the emulator, but for the files in `keep`: none for
/// "reconfigure". What it replaces for the first time is copied beside. Blocks.
pub fn write_seed(app: &App, pack: &PackId, keep: &[PathBuf]) -> Result<()> {
    let Some((found, folder)) = seeded(app, pack)? else { return Ok(()) };
    let _alone = settings_alone(app);
    let mut cleaned = BTreeSet::new();
    for file in files_of(&found.folder, app.machine.capabilities.system)? {
        if keep.contains(&file.name) {
            continue;
        }
        let target = folder.join(&file.name);
        let parent = target.parent().unwrap_or(&folder);
        check_place(app, parent)?;
        fs::create_dir_all(parent)?;
        if cleaned.insert(parent.to_owned()) {
            files::remove_leftovers(parent)?;
        }
        files::remove_or_empty(&backup::beside(&target, FORMER_STAGED))?;

        let bytes = fill(app, &found.pack, &file.source, files::read_shared(&file.source)?)?;
        match files::read_shared(&target) {
            // No copy beside either: uninstalling would give back our own file as the player's.
            Ok(present) if present == bytes => continue,
            Ok(present) => backup::keep_first(&target, BACKUP, &present)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(anyhow::anyhow!("{}: {error}", target.display()).into()),
        }
        files::write_atomically(&target, &bytes)?;
        log::info!("{}: settings written: {}", found.pack.id, file.name.display());
    }
    Ok(())
}

/// Where the emulator this PC starts keeps its settings. `None`: the pack has none.
///
/// What is started decides, never which folder exists: a removed Flatpak leaves its own behind.
pub fn config_folder(app: &App, pack: &Pack) -> Option<PathBuf> {
    let config = pack.config.as_ref()?;
    let written = match &config.native_dest {
        Some(native) if !launcher_here(app, pack).0.ends_with("flatpak") => native,
        _ => &config.dest,
    };
    Some(app.machine.programs.expand(written, &places(app, super::merge::app_ids(pack))).into())
}

/// Refuses to write in a folder that, once every link is followed, is neither the player's nor GameCore's, or
/// is one the system runs files from.
///
/// # Errors
/// 403, with the folder.
pub fn check_place(app: &App, folder: &Path) -> Result<()> {
    let roots = app.paths.roots();
    // What does not exist yet is made by GameCore, and leads nowhere else.
    let real = folder.ancestors().find_map(|above| {
        let missing = folder.strip_prefix(above).ok()?;
        let is_plain = missing.components().all(|part| matches!(part, Component::Normal(_)));
        above.canonicalize().ok().filter(|_| is_plain).map(|real| real.join(missing))
    });
    let inside = |root: &Path| Some(real.as_ref()?.strip_prefix(root.canonicalize().ok()?).ok()?.to_owned());
    // Windows: the canonical path has no short name, no junction and no dot at the end.
    let is_of_player = |inside: PathBuf| {
        let folder = inside.to_string_lossy().replace('\\', "/");
        !is_run_by_the_system(&folder, app.machine.capabilities.system)
    };
    if inside(&roots.data).is_some() || inside(&roots.home).is_some_and(is_of_player) {
        return Ok(());
    }
    let detail = format!("{} is outside the folders GameCore writes in", folder.display());
    Err(Error::refused(axum::http::StatusCode::FORBIDDEN, detail))
}

/// The pack whose seed this one uses, and the folder it goes to.
fn seeded(app: &App, pack: &PackId) -> Result<Option<(Found, PathBuf)>> {
    let unknown = || Error::not_found(format!("No system or application is named {pack}."));
    let owner = owner(app, pack).ok_or_else(unknown)?;
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    let found = packs.get(&owner.id).cloned().ok_or_else(unknown)?;
    Ok(config_folder(app, &owner).map(|folder| (found, folder)))
}

/// One file of the seed, as an install writes it. `None`: the pack has no such file.
pub(super) fn seed_text(app: &App, pack: &Pack, name: &Path) -> Result<Option<String>> {
    let Some((found, _)) = seeded(app, &pack.id)? else { return Ok(None) };
    let files = files_of(&found.folder, app.machine.capabilities.system)?;
    let Some(file) = files.into_iter().find(|file| file.name == name) else { return Ok(None) };
    let bytes = fill(app, &found.pack, &file.source, files::read_shared(&file.source)?)?;
    Ok(Some(String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{}: not text", file.source.display()))?))
}

pub(super) struct SeedFile {
    /// Relative to the settings folder.
    pub name: PathBuf,
    pub source: PathBuf,
}

/// `seed/linux` and `seed/windows` hold what differs, and win over the rest of `seed/`.
pub(super) fn files_of(pack: &Path, system: Os) -> Result<Vec<SeedFile>> {
    let seed = pack.join("seed");
    let mut found = Vec::new();
    list(&seed.join(folder_of(system)), Path::new(""), &mut found)?;
    let own = found.len();
    list(&seed, Path::new(""), &mut found)?;
    let mut index = 0;
    let names: BTreeSet<PathBuf> = found.iter().take(own).map(|file| file.name.clone()).collect();
    found.retain(|file| {
        index += 1;
        let is_of_a_system = [Os::Linux, Os::Windows].iter().any(|it| file.name.starts_with(folder_of(*it)));
        index <= own || (!is_of_a_system && !names.contains(&file.name))
    });
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn folder_of(system: Os) -> &'static str {
    match system {
        Os::Linux => "linux",
        Os::Windows => "windows",
    }
}

fn list(folder: &Path, name: &Path, found: &mut Vec<SeedFile>) -> io::Result<()> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = name.join(entry.file_name());
        // Of the entry itself: a link in a pack of the owner is not followed.
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &name, found)?;
        } else if kind.is_file() {
            found.push(SeedFile { name, source: entry.path() });
        }
    }
    Ok(())
}

/// The bytes of a seed file, with the folders of this PC in the place of the tokens.
fn fill(app: &App, pack: &Pack, source: &Path, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let suffix = source.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if BINARY.contains(&suffix.as_str()) {
        return Ok(bytes);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => return Ok(error.into_bytes()),
    };
    let places = places(app, super::merge::app_ids(pack));
    let filled = Regex::new("@[A-Z_]+@")?.replace_all(&text, |token: &regex::Captures<'_>| {
        let folder = app.machine.programs.expand(&token[0], &places);
        if suffix == "json" {
            // Ryujinx compares its paths as text, with Windows' own separator.
            let quoted = serde_json::Value::from(folder).to_string();
            quoted.trim_matches('"').to_owned()
        } else if app.machine.capabilities.system == Os::Windows {
            folder.replace('\\', "/")
        } else {
            folder
        }
    });
    Ok(filled.into_owned().into_bytes())
}

#[cfg(test)]
mod tests;
