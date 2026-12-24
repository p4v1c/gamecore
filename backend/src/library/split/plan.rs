//! What would move. Only reads.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use platform::files;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use super::console;
use crate::{
    foundation::{PackId, errors::Result, paths::Paths, text},
    library::{games, ids, ids::names},
    media,
    packs::Pack,
};

const COVERS: [&str; 4] = [".png", ".jpg", ".webp", ".miss"];

pub type Packs = BTreeMap<PackId, Arc<Pack>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    /// `rom`, `save`, `cover`...
    pub what: &'static str,
}

/// What stays where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    pub why: String,
    /// The old tile stays for it.
    pub is_game: bool,
}

/// One old tile and its successors.
#[derive(Debug)]
pub struct Split {
    pub old: PackId,
    pub new: Vec<PackId>,
    /// The successor that owns the emulator.
    pub owner: PackId,
    /// Where each game goes, by its file name.
    pub games: BTreeMap<String, PackId>,
    /// What is filed under a game, then the game itself.
    pub moves: Vec<Move>,
    pub kept: Vec<Kept>,
    /// The hours: a name, and its new system.
    pub hours: Vec<(String, PackId)>,
}

impl Split {
    /// The old tile stays while a game is left in its folder.
    pub fn keeps_tile(&self) -> bool {
        self.kept.iter().any(|kept| kept.is_game)
    }

    fn is_kept(&self, name: &str) -> bool {
        self.kept.iter().any(|kept| kept.path.file_name().is_some_and(|it| it == name))
    }
}

/// One split for each tile of `grid` whose pack was replaced by others.
pub fn plan(paths: &Paths, packs: &Packs, grid: &[Value]) -> Result<Vec<Split>> {
    let mut splits = Vec::new();
    for tile in grid {
        let old =
            tile.get("id").and_then(Value::as_str).and_then(PackId::parse).and_then(|id| packs.get(&id));
        let Some(old) = old.filter(|pack| !pack.superseded_by.is_empty()) else { continue };
        let new: Vec<&Pack> =
            old.superseded_by.iter().filter_map(|id| packs.get(id)).map(Arc::as_ref).collect();
        let by_extension = console::unique_extensions(&new);
        let mut split = Split {
            old: old.id.clone(),
            new: new.iter().map(|pack| pack.id.clone()).collect(),
            owner: old.shares_emulator.clone().unwrap_or_else(|| old.id.clone()),
            games: BTreeMap::new(),
            moves: Vec::new(),
            kept: Vec::new(),
            hours: Vec::new(),
        };
        plan_folder(paths, tile, old, &new, &by_extension, &mut split)?;
        find_moved(paths, &new, &mut split);
        plan_bezels(paths, &mut split);
        plan_hours(paths, &by_extension, &mut split)?;
        splits.push(split);
    }
    Ok(splits)
}

fn plan_folder(
    paths: &Paths,
    tile: &Value,
    old: &Pack,
    new: &[&Pack],
    by_extension: &BTreeMap<String, PackId>,
    split: &mut Split,
) -> Result<()> {
    let written = tile.get("romsPath").and_then(Value::as_str).unwrap_or_default();
    let Some(folder) = paths.resolve_data_path(written).filter(|folder| folder.is_dir()) else {
        return Ok(());
    };
    let mut extensions: Vec<String> = tile
        .get("extensions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pattern| pattern.as_str().map(str::to_owned))
        .collect();
    extensions.extend(old.roms.iter().flat_map(|roms| roms.extensions.clone()));

    let entries = games::children(&folder)?;
    let is_rom = |name: &str| games::matches_any(&name.to_lowercase(), &extensions);
    let (roms, mut others): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .filter(|entry| !entry.name.starts_with('.'))
        .partition(|entry| entry.path.is_file() && is_rom(&entry.name));
    for rom in roms {
        let stem = text::stem(&rom.name);
        let (companions, left): (Vec<_>, Vec<_>) =
            others.into_iter().partition(|other| other.path.is_file() && text::stem(&other.name) == stem);
        others = left;
        let system = console::system_of(&rom.path, by_extension, new);
        let target = system.as_ref().and_then(|id| new.iter().find(|pack| pack.id == *id)).copied();
        let folder = target.and_then(|pack| paths.resolve_data_path(&written_folder(pack)));
        let (target, folder) = match (target, folder) {
            (Some(target), Some(folder)) => (target, folder),
            _ => {
                keep(split, rom.path, "cannot tell which system it is".to_owned(), companions);
                continue;
            }
        };
        // Found now, not half way: a save goes with its game or stays with it.
        let taken = std::iter::once(&rom).chain(&companions).map(|entry| folder.join(&entry.name));
        if let Some(taken) = taken.into_iter().find(|place| place.symlink_metadata().is_ok()) {
            keep(split, rom.path, format!("{} already exists", taken.display()), companions);
            continue;
        }
        if !is_same_disk(&rom.path, &folder)? {
            keep(split, rom.path, "on another disk".to_owned(), companions);
            continue;
        }
        for companion in companions {
            let is_save = text::suffix(&companion.name).eq_ignore_ascii_case(".sav");
            let what = if is_save { "save" } else { "companion" };
            split.moves.push(Move { to: folder.join(&companion.name), from: companion.path, what });
        }
        split.moves.extend(filed_under(paths, &old.id, target, &rom.path, &rom.name));
        split.moves.push(Move { to: folder.join(&rom.name), from: rom.path, what: "rom" });
        split.games.insert(rom.name, target.id.clone());
    }
    split.kept.extend(others.into_iter().map(|entry| Kept {
        path: entry.path,
        why: "not a game".to_owned(),
        is_game: false,
    }));
    // Two dumps of one title can share a file: the first game takes it.
    let mut seen = BTreeSet::new();
    split.moves.retain(|step| seen.insert(step.from.clone()));
    Ok(())
}

/// The games a run that was cut has moved: their hours and their choice of bezel may still have to follow.
fn find_moved(paths: &Paths, new: &[&Pack], split: &mut Split) {
    for pack in new {
        let folder = paths.resolve_data_path(&written_folder(pack));
        for entry in folder.and_then(|folder| games::children(&folder).ok()).into_iter().flatten() {
            if !split.is_kept(&entry.name) {
                split.games.entry(entry.name).or_insert_with(|| pack.id.clone());
            }
        }
    }
}

fn keep(split: &mut Split, rom: PathBuf, why: String, companions: Vec<games::Entry>) {
    split.kept.push(Kept { path: rom, why, is_game: true });
    let with_it =
        |entry: games::Entry| Kept { path: entry.path, why: "stays with its game".to_owned(), is_game: true };
    split.kept.extend(companions.into_iter().map(with_it));
}

/// As a tile says it.
pub fn written_folder(pack: &Pack) -> String {
    let own = pack.roms.as_ref().and_then(|roms| roms.dir.clone());
    own.unwrap_or_else(|| format!("emu/{}", pack.id))
}

/// `folder` may not exist yet: its first parent that does tells.
fn is_same_disk(file: &Path, folder: &Path) -> io::Result<bool> {
    let there = folder.ancestors().find(|place| place.exists()).unwrap_or(folder);
    files::is_same_disk(file, there)
}

/// What is filed under the old system for this game.
fn filed_under(paths: &Paths, old: &PackId, new: &Pack, rom: &Path, name: &str) -> Vec<Move> {
    let stem = text::stem(name);
    let mut moves = Vec::new();
    let mut add = |folder: PathBuf, file: String, what| {
        let (from, to) = (folder.join(old.as_str()).join(&file), folder.join(new.id.as_str()).join(&file));
        moves.push(Move { from, to, what });
    };
    for suffix in COVERS {
        add(paths.covers(), format!("{stem}{suffix}"), "cover");
    }
    add(paths.metadata(), format!("{stem}.json"), "metadata");
    // As the present editions named it, and as this one does.
    let folders = BTreeSet::from([names::media_key(name), media::folder_name(name)]);
    for folder in folders {
        add(paths.media(), folder, "media");
    }
    let kind = new.per_game.as_ref().and_then(|settings| settings.key);
    if let Some(id) = ids::read(None, kind, rom, &ids::Checksums::default()).game_id {
        add(paths.per_game(), format!("{id}.json"), "per-game");
    }
    let own_bezels = fs::read_dir(paths.overlays().join(old.as_str())).into_iter().flatten().flatten();
    for picture in own_bezels.filter_map(|entry| entry.file_name().into_string().ok()) {
        let is_picture = text::suffix(&picture).eq_ignore_ascii_case(".png");
        if is_picture && names::identity(&picture) == names::identity(name) {
            add(paths.overlays(), picture, "bezel");
        }
    }
    moves.retain(|step| step.from.exists());
    moves
}

/// `mgba.gba.png`, the bezel of one console of the old tile, is the one of the new system.
fn plan_bezels(paths: &Paths, split: &mut Split) {
    for id in &split.new {
        let from = paths.overlays().join(format!("{}.{id}.png", split.old));
        let to = paths.overlays().join(format!("{id}.png"));
        if from.is_file() && to.exists() {
            let why = format!("{id}.png already exists");
            split.kept.push(Kept { path: from, why, is_game: false });
        } else if from.is_file() {
            split.moves.push(Move { from, to, what: "bezel" });
        }
    }
}

fn plan_hours(paths: &Paths, by_extension: &BTreeMap<String, PackId>, split: &mut Split) -> Result<()> {
    let settings = format!("{}:settings", split.old);
    for name in names_with_hours(&paths.config_file("playtime.db"), &split.old)? {
        // A game that is no more on the disk follows its extension. One that stays keeps its hours.
        let stays = split.is_kept(&name);
        let by_name = || by_extension.get(&text::suffix(&name).to_lowercase()).filter(|_| !stays);
        let target =
            if name == settings { Some(&split.owner) } else { split.games.get(&name).or_else(by_name) };
        if let Some(target) = target.cloned() {
            split.hours.push((name, target));
        }
    }
    Ok(())
}

/// Of every profile. Read without the right to write: a plan changes nothing.
fn names_with_hours(database: &Path, system: &PackId) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    if !database.is_file() {
        return Ok(names);
    }
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    for table in ["playtime", "profile_playtime"] {
        if connection.table_exists(None, table)? {
            let mut rows =
                connection.prepare(&format!("SELECT game_key FROM {table} WHERE system_id = ?1"))?;
            for name in rows.query_map([system.as_str()], |row| row.get(0))? {
                names.insert(name?);
            }
        }
    }
    Ok(names)
}
