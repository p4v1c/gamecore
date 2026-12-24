//! What becomes of a file that could start any program: a port, a file for the emulator, or a refusal.

use std::{
    fs::{self, File},
    path::Path,
};

use axum::http::StatusCode;
use platform::EnvChange;
use serde_json::Value;

use super::{
    header::Header,
    mame,
    permission::{Script, is_allowed},
};
use crate::{
    App,
    foundation::{Error, GameKey, PackId, errors::Result, text},
    packs::{self, LaunchPlan, PlanKind, PortScript, Ready, Tile},
};

/// The launch of a script. `Ok(None)`: this file is not a port, the emulator runs it. A refusal says how to
/// allow it. Blocks; the library asks it for each script of a list, so it reads one small file and no more.
///
/// The header, and so the folders of saves about to be moved, are of the very text that is allowed: `launch`
/// starts the script only if it is still the same.
pub fn plan(app: &App, tile: &Tile, rom: &Path) -> Result<Option<LaunchPlan>> {
    if !could_run(app, rom) {
        return Ok(None);
    }
    match fs::metadata(rom) {
        Ok(found) if found.is_dir() => return Ok(None),
        // `launch` has its own sentences for a game that is gone.
        Err(_) if !is_command(app, rom) => return Ok(None),
        _ => {}
    }
    let script = Script::open(rom).map_err(|error| {
        log::warn!("{}: {error}", rom.display());
        not_allowed(app, rom)
    })?;
    let is_port = judge(app, tile, rom, &script)?;
    Ok(is_port.then(|| port(app, tile, rom, &script)))
}

/// A file the emulator reads long after it was checked, a MAME command file or a shortcut, opened so that
/// nobody can change it on Windows while the answer lives. `None`: this file starts nothing. One that is gone
/// is refused: another could come in its place before the emulator reads it. Blocks.
pub fn hold(app: &App, tile: &Tile, rom: &Path) -> Result<Option<File>> {
    if !is_command(app, rom) || rom.is_dir() {
        return Ok(None);
    }
    let changed = || Error::refused(StatusCode::FORBIDDEN, format!("{} changed as it started", name_of(rom)));
    // A pipe would never answer.
    if !rom.is_file() {
        return Err(changed());
    }
    let held = app.machine.ports.hold(rom)?;
    judge(app, tile, rom, &Script::read(&held)?).map_err(|_| changed())?;
    Ok(Some(held))
}

/// When the game of a port draws, as its script says it. `None`: it does not say. Blocks.
pub fn ready(app: &App, port: &PortScript) -> Option<Ready> {
    let script = Script::open(&port.path).ok()?;
    let is_same = port.sha256.is_none_or(|allowed| allowed == script.sha256());
    is_same.then(|| header(app, &port.path, &script).ready())?
}

pub fn header<'a>(app: &'a App, path: &'a Path, script: &Script) -> Header<'a> {
    Header::read(&*app.machine.ports, path, &app.paths.roots().home, &script.text)
}

fn could_run(app: &App, rom: &Path) -> bool {
    suffix_of(rom) == app.machine.ports.suffix() || is_command(app, rom)
}

/// A MAME command file, or what Windows would run.
fn is_command(app: &App, rom: &Path) -> bool {
    suffix_of(rom) == mame::SUFFIX || app.machine.ports.needs_permission(rom)
}

/// Whether this is a port. `Ok(false)`: it is a file for the emulator, and starts nothing else.
fn judge(app: &App, tile: &Tile, rom: &Path, script: &Script) -> Result<bool> {
    let needs_permission = app.machine.ports.needs_permission(rom);
    let is_script = suffix_of(rom) == app.machine.ports.suffix();
    let is_allowed = is_allowed(app, rom, script);
    if is_script && is_allowed && is_listed(app, tile, rom) {
        return Ok(true);
    }
    if suffix_of(rom) == mame::SUFFIX {
        let mut patterns = tile.extensions.iter().flatten();
        let is_for_mame = patterns.any(|pattern| pattern.eq_ignore_ascii_case("*.cmd"));
        if (is_for_mame || !needs_permission) && mame::names_a_game(&script.text) {
            return Ok(false);
        }
        if !needs_permission {
            let detail = format!("{} asks MAME for more than a game", name_of(rom));
            return Err(Error::refused(StatusCode::FORBIDDEN, detail));
        }
    }
    // A script in the folder of a game is a file of that game.
    if is_allowed || (is_script && !needs_permission && !is_listed(app, tile, rom)) {
        return Ok(false);
    }
    Err(not_allowed(app, rom))
}

/// Whether the library lists it: directly in the ROM folder, once every link is followed.
fn is_listed(app: &App, tile: &Tile, rom: &Path) -> bool {
    let folder = tile.roms_path.as_deref().and_then(|written| app.paths.resolve_data_path(written));
    let folder = folder.and_then(|folder| folder.canonicalize().ok());
    let rom = rom.canonicalize().ok();
    folder.is_some_and(|folder| rom.is_some_and(|rom| rom.parent() == Some(&folder)))
}

fn port(app: &App, tile: &Tile, rom: &Path, script: &Script) -> LaunchPlan {
    let ports = &app.machine.ports;
    let command = ports.command(rom);
    let name = name_of(rom);
    LaunchPlan {
        label: text::stem(&name).to_owned(),
        game: GameKey { game_key: name, system_id: tile.id.clone() },
        kind: PlanKind::Port,
        // It runs without the emulator: neither its checks nor its settings are a port's concern.
        pack: None,
        rom: Some(rom.to_owned()),
        program: command.program,
        args: command.args,
        env: EnvChange::default(),
        folder: None,
        as_user: runs_as_user(app, tile),
        fullscreen: None,
        port: Some(PortScript {
            path: rom.to_owned(),
            sha256: ports.needs_permission(rom).then(|| script.sha256()),
            saves: header(app, rom, script).saves(),
        }),
    }
}

/// The pack decides for its whole console, else the tile the owner wrote.
fn runs_as_user(app: &App, tile: &Tile) -> bool {
    let pack = PackId::parse(&tile.id.as_str().to_lowercase()).and_then(|id| packs::pack(app, &id));
    match pack {
        Some(pack) => pack.launch.as_ref().is_some_and(|launch| launch.as_user),
        None => tile.others.get("asUser").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn not_allowed(app: &App, rom: &Path) -> Error {
    let name = name_of(rom);
    let name = text::stem(&name);
    let detail = if app.machine.ports.needs_permission(rom) {
        format!(
            "{name} is not allowed on this PC, or its file changed. On the desktop, open “GameCore - Games to \
             allow”."
        )
    } else {
        format!("{name} is not allowed on this PC. On the desktop, run “gamecore-port” in a terminal.")
    };
    Error::refused(StatusCode::FORBIDDEN, detail)
}

/// In lower case, with its dot.
pub fn suffix_of(path: &Path) -> String {
    text::suffix(&name_of(path)).to_lowercase()
}

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests;
