//! The pictures a theme may choose from, and the logos of the tiles. Read from the folders and never from the
//! catalogue: the grid costs a few looks at the disk. Spec 02 §1.3.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use platform::files;

use crate::{
    foundation::{PackId, paths::Paths, text},
    packs::Tile,
};

/// The first one wins inside a folder.
const SUFFIXES: [&str; 5] = [".webp", ".png", ".jpg", ".jpeg", ".svg"];
const LOGOS: [&str; 2] = ["logo.png", "logo.svg"];
const LONGEST_NAME: usize = 32;

/// Every picture of a tile by its name. `console` is the photo of the machine. A later folder wins name by
/// name: a pack replaced by the owner keeps the photo of the one that was shipped.
pub fn pictures(paths: &Paths, tile_id: &str) -> BTreeMap<String, PathBuf> {
    let id = tile_id.to_lowercase();
    let mut found = BTreeMap::new();
    if !is_plain_name(&id) {
        return found;
    }
    for tier in [paths.shipped_packs(), paths.remote_packs(), paths.local_packs()] {
        found.extend(pictures_in(&tier.join(&id).join("art")));
    }
    found.extend(pictures_in(&paths.art().join(&id)));
    found
}

fn pictures_in(folder: &Path) -> BTreeMap<String, PathBuf> {
    let mut best: BTreeMap<String, (usize, PathBuf)> = BTreeMap::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let name = text::stem(&file).to_lowercase();
        let Some(rank) = SUFFIXES.iter().position(|suffix| *suffix == text::suffix(&file)) else { continue };
        let candidate = (rank, entry.path());
        let is_better = best.get(&name).is_none_or(|present| candidate < *present);
        if is_better && is_plain_name(&name) && candidate.1.is_file() {
            best.insert(name, candidate);
        }
    }
    best.into_iter().map(|(name, (_, path))| (name, path)).collect()
}

/// It travels in addresses and is a key the themes read.
fn is_plain_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.len() <= LONGEST_NAME
        && name.bytes().next().is_some_and(is_plain)
        && name.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

/// `{name: address}`. The date in the address makes a replaced picture a new one.
pub fn addresses(paths: &Paths, tile_id: &str) -> BTreeMap<String, String> {
    let address = |(name, path): (String, PathBuf)| {
        let changed = fs::metadata(path).and_then(|found| found.modified()).ok()?;
        let seconds = changed.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let address = format!("/api/systems/{tile_id}/art/{name}?v={seconds}");
        Some((name, address))
    };
    pictures(paths, tile_id).into_iter().filter_map(address).collect()
}

/// The logo a tile names as `assets/logos/<file>`: the owner's file, then the pack of the tile that names it,
/// then the pack of that id. The tile first: an old `mgba` tile names `gba.png`, which is a pack too.
pub fn logo(paths: &Paths, tiles: &[Tile], file: &str) -> Option<PathBuf> {
    if file.contains(['/', '\\', ':']) || file.starts_with('.') || files::names_another_place(file) {
        return None;
    }
    let own = paths.logos().join(file);
    if own.is_file() {
        return Some(own);
    }
    let names_it = |tile: &&Tile| text::base_name(&tile.icon_path).eq_ignore_ascii_case(file);
    let of_tiles = tiles.iter().filter(names_it).find_map(|tile| pack_logo(paths, tile.id.as_str()));
    of_tiles.or_else(|| pack_logo(paths, text::stem(file)))
}

fn pack_logo(paths: &Paths, id: &str) -> Option<PathBuf> {
    let id = PackId::parse(&id.to_lowercase())?;
    let tiers = [paths.local_packs(), paths.remote_packs(), paths.shipped_packs()];
    let places = tiers.iter().flat_map(|tier| LOGOS.map(|logo| tier.join(id.as_str()).join(logo)));
    places.into_iter().find(|path| path.is_file())
}
