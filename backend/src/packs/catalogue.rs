//! The catalogue and the grid made from it: the packs, and the tiles of `systems.json` and `apps.json`.
//! Spec 07 §1.1, §1.4; 02 §1.10.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, PoisonError},
};

use axum::http::StatusCode;
use platform::files;
use serde_json::Value;

use super::{
    Pack, PackKind, Tile, backup,
    loader::Found,
    merge::{Merge, Merged, Newcomers, in_order, launcher_on},
    places,
    tile::icon_path,
};
use crate::{
    App,
    emulators::{self, ProgramState},
    foundation::{
        Error, PackId,
        errors::Result,
        json_store::{JsonStore, Loaded},
    },
};

/// A row is kept as it is written, whatever is in it.
pub(super) type Rows = JsonStore<Vec<Value>>;

/// Who brought a pack: decides what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackOrigin {
    /// With the release.
    Shipped,
    /// Put in `config/catalog.d` by the owner.
    Local,
    /// By the signed channel.
    Remote,
}

#[derive(Debug, Clone)]
pub struct ListedPack {
    pub pack: Arc<Pack>,
    pub origin: PackOrigin,
    /// `assets/logos/nes.png`, as a tile names it. `None`: the pack has none.
    pub logo: Option<String>,
    /// The owner took its tile off: an update does not bring it back.
    pub is_removed: bool,
    /// Privileged fields it asked for and did not get: it did not come with the release.
    pub restricted: Vec<String>,
}

/// Every pack of this system, on the grid or not, in the order of the grid. Blocks the first time.
pub fn every_pack(app: &App) -> Result<Vec<ListedPack>> {
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    let removed = app.packs.removed.read();
    let listed =
        in_order(&packs).into_iter().filter_map(|pack| packs.get(&pack.id)).map(|found| ListedPack {
            pack: found.pack.clone(),
            origin: found.origin,
            logo: found.logo().map(|_| icon_path(&found.pack)),
            is_removed: removed.contains(found.pack.id.as_str()),
            restricted: found.restricted.clone(),
        });
    Ok(listed.collect())
}

/// The bezel that comes with each pack: its name in the player's folder, and the picture. Blocks.
pub fn shipped_bezels(app: &App) -> Vec<(String, PathBuf)> {
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    let of_pack = |found: &Found| {
        let picture = found.folder.join("art/bezel.png");
        Some((found.pack.overlay.as_ref()?.asset.clone()?, picture)).filter(|(_, picture)| picture.is_file())
    };
    packs.values().filter_map(of_pack).collect()
}

/// Every row of `systems.json` and `apps.json`, in their order, launchers without tokens. Blocks.
///
/// # Errors
/// A file that cannot be read is a refusal that names it.
pub fn tiles(app: &App) -> Result<Arc<[Tile]>> {
    let mut tiles = Vec::new();
    for store in [&app.packs.systems, &app.packs.apps] {
        for row in rows(store)?.iter() {
            match Tile::read(row) {
                Ok(mut tile) => {
                    for text in [&mut tile.path, &mut tile.args] {
                        *text = app.machine.programs.expand(text, &places(app, &[]));
                    }
                    tiles.push(tile);
                }
                Err(error) => log::warn!("{}: a tile is left out: {error}", store.path().display()),
            }
        }
    }
    Ok(tiles.into())
}

fn rows(store: &Rows) -> Result<Arc<Vec<Value>>> {
    match store.load() {
        Loaded::Missing => Ok(Arc::default()),
        Loaded::Good(rows) => Ok(rows),
        Loaded::Unreadable(reason) => {
            let detail = format!("Failed to load {}: {reason}", file_name(store));
            Err(Error::refused(StatusCode::INTERNAL_SERVER_ERROR, detail))
        }
    }
}

fn file_name(store: &Rows) -> String {
    store.path().file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Brings the grid in step with the catalogue and keeps what the owner changed. Gives a remark for each
/// change, and for each tile that was not added. Blocks.
pub fn merge_grid(app: &App) -> Result<Vec<String>> {
    let _alone = app.packs.grid.lock().unwrap_or_else(PoisonError::into_inner);
    let mut notes = Vec::new();
    let is_present = |pack: &Pack| is_present(app, pack);
    let mut newcomers = Newcomers::Present(&is_present);
    if let Loaded::Unreadable(reason) = app.packs.removed.load() {
        // Else everything the owner took off would be back.
        notes.push(format!("catalog-removed.json unreadable ({reason}) — no tile is added"));
        newcomers = Newcomers::Nobody;
    }
    for (store, kind) in files_of(app) {
        match rows(store) {
            Ok(rows) => notes.extend(merge(app, store, &rows, kind, &newcomers)?),
            // Never written over: a comma forgotten by hand must not cost the grid.
            Err(error) => notes.push(format!("{} — left untouched", error.words())),
        }
    }
    for note in &notes {
        log::info!("grid: {note}");
    }
    Ok(notes)
}

/// The owner wants these: forgets that they were removed, then merges the grid. An emulator that only came
/// with them gets no tile, now or at the next update. Blocks.
pub fn add_tiles(app: &App, asked: &[PackId]) -> Result<Vec<String>> {
    let _alone = app.packs.grid.lock().unwrap_or_else(PoisonError::into_inner);
    let packs = app.packs.loader.packs(&app.paths, app.machine.capabilities.system);
    let mut on_grid = BTreeSet::new();
    for (store, _) in files_of(app) {
        on_grid.extend(
            rows(store)?.iter().filter_map(|row| row.get("id").and_then(Value::as_str)).map(str::to_owned),
        );
    }
    let owner = |pack: &Pack| pack.shares_emulator.clone().unwrap_or_else(|| pack.id.clone());
    let programs: BTreeSet<PackId> =
        asked.iter().filter_map(|id| packs.get(id)).map(|found| owner(&found.pack)).collect();
    let came_along = packs.values().map(|found| &found.pack).filter(|pack| {
        pack.superseded_by.is_empty()
            && programs.contains(&owner(pack))
            && !asked.contains(&pack.id)
            && !on_grid.contains(pack.id.as_str())
    });
    let came_along: Vec<String> = came_along.map(|pack| pack.id.to_string()).collect();
    app.packs.removed.change(|removed| {
        removed.retain(|id| !asked.iter().any(|asked| asked.as_str() == id));
        removed.extend(came_along);
        Ok(())
    })?;
    let mut notes = Vec::new();
    for (store, kind) in files_of(app) {
        notes.extend(merge(app, store, &rows(store)?, kind, &Newcomers::Asked(asked))?);
    }
    Ok(notes)
}

/// Takes these off the grid, and remembers it so that no update adds them. Also for a pack without a tile
/// whose emulator came with another one. Games and saves stay. Blocks.
pub fn remove_tiles(app: &App, packs: &[PackId]) -> Result<()> {
    let _alone = app.packs.grid.lock().unwrap_or_else(PoisonError::into_inner);
    let is_named = |row: &Value| {
        row.get("id").and_then(Value::as_str).is_some_and(|id| packs.iter().any(|pack| pack.as_str() == id))
    };
    let mut kept = Vec::new();
    for (store, _) in files_of(app) {
        kept.push((store, rows(store)?));
    }
    // First: a cut between the two leaves a tile the owner sees, not one that comes back by itself.
    app.packs.removed.change(|removed| {
        removed.extend(packs.iter().map(PackId::to_string));
        Ok(())
    })?;
    for (store, rows) in kept {
        if rows.iter().any(is_named) {
            write(store, &rows, rows.iter().filter(|row| !is_named(row)).cloned().collect())?;
        }
    }
    Ok(())
}

fn files_of(app: &App) -> [(&Rows, PackKind); 2] {
    [(&app.packs.systems, PackKind::Emulator), (&app.packs.apps, PackKind::App)]
}

fn merge(
    app: &App,
    store: &Rows,
    rows: &[Value],
    kind: PackKind,
    newcomers: &Newcomers<'_>,
) -> Result<Vec<String>> {
    let system = app.machine.capabilities.system;
    let Merged { rows: merged, notes, is_changed } = Merge {
        packs: &app.packs.loader.packs(&app.paths, system),
        kind,
        system,
        removed: &app.packs.removed.read(),
        newcomers,
        expand: &|text| app.machine.programs.expand(text, &places(app, &[])),
        is_there: &|path| is_launcher_there(app, path),
    }
    .run(rows);
    if is_changed {
        write(store, rows, merged)?;
    }
    Ok(notes)
}

/// `seen`: what the change was made from. The first change ever leaves a copy of the owner's file beside.
fn write(store: &Rows, seen: &[Value], rows: Vec<Value>) -> Result<()> {
    if let Ok(bytes) = files::read_shared(store.path()) {
        backup::keep_first(store.path(), "bak-merge", &bytes)?;
    }
    store.change(|present| {
        if present.as_slice() != seen {
            return Err(Error::conflict(format!(
                "{} was changed at this very moment. Try again.",
                file_name(store)
            )));
        }
        *present = rows;
        Ok(())
    })
}

/// The launcher this PC would use for a pack, tokens kept.
pub(super) fn launcher_here(app: &App, pack: &Pack) -> (String, String) {
    launcher_on(pack, app.machine.capabilities.system, &|path| is_launcher_there(app, path))
}

/// Whether a launcher written in the grid would start something.
fn is_launcher_there(app: &App, written: &str) -> bool {
    let path = app.machine.programs.expand(written, &places(app, &[]));
    if path.contains(['/', '\\']) {
        // Relative: to the program's folder.
        let path = app.paths.roots().root.join(path);
        return app.machine.programs.is_launcher_there(&path.to_string_lossy());
    }
    app.machine.programs.is_launcher_there(&path)
}

/// Whether the program of a pack is on this PC: only then does an update show its tile.
fn is_present(app: &App, pack: &Pack) -> bool {
    let native = pack.launch.as_ref().and_then(|launch| launch.prefer_if_present.as_ref());
    if pack.ports_only || native.is_some_and(|native| is_launcher_there(app, &native.path)) {
        return true;
    }
    if pack.install.is_none() {
        // Nobody can tell. An application of the release is offered on Linux; a PC with Windows that chose
        // none must not get one at each update.
        return app.machine.capabilities.system == platform::Os::Linux;
    }
    // An old pack without blocks may come from a PC with the other system.
    if !pack.install.as_ref().is_some_and(|install| install.is_for(app.machine.capabilities.system)) {
        return false;
    }
    // "Unknown" keeps the tile: a list that cannot be read is not an empty one.
    emulators::program_state(app, &pack.id) != ProgramState::Missing
}

#[cfg(test)]
mod tests;
