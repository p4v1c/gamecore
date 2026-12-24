//! Which of the new systems a game of an old shared one belongs to.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use crate::{
    foundation::{PackId, text},
    packs::Pack,
};

/// A GameCube and a Wii disc carry a word at a fixed place of their header.
const WORDS: [(usize, [u8; 4], &str); 2] =
    [(0x18, [0x5D, 0x1C, 0x9E, 0xA3], "wii"), (0x1C, [0xC2, 0x33, 0x9F, 0x3D], "gamecube")];
/// Where that header begins inside a container.
const CONTAINERS: [(&[u8; 4], u64); 3] = [(b"RVZ\x01", 0x58), (b"WIA\x01", 0x58), (b"CISO", 0x8000)];

/// `.gbc` for one system only: that is enough to know.
pub fn unique_extensions(packs: &[&Pack]) -> BTreeMap<String, PackId> {
    let mut claims: BTreeMap<String, Vec<&PackId>> = BTreeMap::new();
    for pack in packs {
        for pattern in pack.roms.iter().flat_map(|roms| &roms.extensions) {
            claims.entry(pattern.trim_start_matches('*').to_lowercase()).or_default().push(&pack.id);
        }
    }
    claims
        .into_iter()
        .filter_map(|(ext, ids)| (ids.len() == 1).then(|| Some((ext, (*ids.first()?).clone())))?)
        .collect()
}

/// By its extension, else by the only file of its archive, else by the header of the disc.
pub fn system_of(rom: &Path, by_extension: &BTreeMap<String, PackId>, new: &[&Pack]) -> Option<PackId> {
    let suffix = |name: &str| text::suffix(name).to_lowercase();
    let mut extension = suffix(&rom.file_name()?.to_string_lossy());
    if extension == ".zip" {
        extension = only_member(rom).map_or(extension, |member| suffix(&member));
    }
    if let Some(id) = by_extension.get(&extension) {
        return Some(id.clone());
    }
    let id = disc_console(rom).ok()??;
    new.iter().find(|pack| pack.id.as_str() == id).map(|pack| pack.id.clone())
}

fn only_member(archive: &Path) -> Option<String> {
    let archive = zip::ZipArchive::new(File::open(archive).ok()?).ok()?;
    let mut files = archive.file_names().flatten().filter(|name| !name.ends_with('/'));
    let first = files.next()?.into_owned();
    files.next().is_none().then_some(first)
}

fn disc_console(rom: &Path) -> io::Result<Option<&'static str>> {
    let mut file = File::open(rom)?;
    let mut magic = [0; 4];
    file.read_exact(&mut magic)?;
    if &magic == b"WBFS" {
        return Ok(Some("wii"));
    }
    let start = CONTAINERS.iter().find(|(name, _)| **name == magic).map_or(0, |(_, at)| *at);
    file.seek(SeekFrom::Start(start))?;
    let mut header = [0; 0x20];
    file.read_exact(&mut header)?;
    Ok(WORDS
        .iter()
        .find(|(at, word, _)| header.get(*at..*at + 4) == Some(word))
        .map(|(_, _, console)| *console))
}
