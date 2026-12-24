//! One game as this feature sees it, and where its files are. The names of the folders are on the players'
//! disks. Spec 03 §6.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;

use super::manifest::Manifest;
use crate::{
    App,
    foundation::{
        Error, PackId, SystemId,
        errors::Result,
        paths::{Paths, existing_inside},
        text,
    },
    library,
    packs::{self, Pack, Scraper, Tile},
};

/// The longest name of a folder.
const LONGEST_KEY: usize = 120;

#[derive(Debug, Clone)]
pub struct Game {
    /// In lower case: it names folders.
    pub system: String,
    pub tile: Tile,
    pub pack: Option<Arc<Pack>>,
    /// The name the library lists, without a folder.
    pub name: String,
    /// The file or the folder, when it is inside the games of its system.
    pub rom: Option<PathBuf>,
}

impl Game {
    /// From an address. Both parts may be anything. Blocks.
    pub fn find(app: &App, system: &str, filename: &str) -> Result<Self> {
        let tile = SystemId::parse(system).and_then(|system| library::find(app, &system));
        let tile = tile.ok_or_else(|| Error::not_found("System not found"))?;
        let game = Self::of(app, &tile, filename);
        // A name with `:` would open a second stream of a file on Windows.
        if ["", ".", ".."].contains(&game.name.as_str()) || platform::files::names_another_place(&game.name) {
            return Err(Error::not_found("Not a game"));
        }
        Ok(game)
    }

    /// Blocks.
    pub fn of(app: &App, tile: &Tile, filename: &str) -> Self {
        let system = tile.id.as_str().to_lowercase();
        let roms = tile.roms_path.as_deref().and_then(|written| app.paths.resolve_data_path(written));
        Self {
            pack: PackId::parse(&system).and_then(|id| packs::pack(app, &id)),
            system,
            tile: tile.clone(),
            name: text::base_name(filename).to_owned(),
            rom: roms.and_then(|roms| existing_inside(&roms, filename)),
        }
    }

    /// What the sources are asked about: the file itself, else its bare name, never what a request spelled.
    pub fn target(&self) -> String {
        self.rom.as_ref().map_or_else(|| self.name.clone(), |rom| rom.to_string_lossy().into_owned())
    }

    /// Names its cover and its text: two games of a series differ after the first dot.
    pub fn stem(&self) -> &str {
        text::stem(&self.name)
    }

    pub fn scraper(&self) -> Scraper {
        self.pack.as_ref().and_then(|pack| pack.scraper.clone()).unwrap_or_default()
    }

    /// `suffix` with its dot.
    pub fn cover(&self, paths: &Paths, suffix: &str) -> PathBuf {
        paths.covers().join(&self.system).join(format!("{}{suffix}", self.stem()))
    }

    pub fn text_file(&self, paths: &Paths) -> PathBuf {
        paths.metadata().join(&self.system).join(format!("{}.json", self.stem()))
    }

    /// Where its manifest and its pictures are, or will be.
    pub fn folder(&self, paths: &Paths) -> PathBuf {
        let folder = paths.media().join(folder_of_system(&self.system));
        folder.join(folder_name(&self.name))
    }

    /// The same, after a look at what the present editions left: they gave one folder to several games of a
    /// series. It goes to the game its manifest names.
    pub fn known_folder(&self, paths: &Paths) -> PathBuf {
        // The list of clips comes here without the lock of the game: a manifest just written must not be
        // taken for the former one.
        static MOVES: Mutex<()> = Mutex::new(());
        let _alone = MOVES.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = self.folder(paths);
        give_to_its_owner(&folder);
        let former = folder.with_file_name(former_folder_name(&self.name));
        if folder != former && !folder.exists() {
            let is_ours = Manifest::read(&former)
                .is_some_and(|found| text::stem(text::base_name(&found.filename)) == self.stem());
            if is_ours && let Err(error) = fs::rename(&former, &folder) {
                log::warn!("{} keeps its former name: {error}", former.display());
            }
        }
        folder
    }
}

/// `Super Mario Bros` has the same folder name in both editions, and may find the manifest of the third there.
fn give_to_its_owner(folder: &Path) {
    let Some(found) = Manifest::read(folder) else { return };
    let owner = text::base_name(&found.filename);
    let key = folder.file_name().unwrap_or_default();
    if key == folder_name(owner).as_str() || key != former_folder_name(owner).as_str() {
        return;
    }
    let own = folder.with_file_name(folder_name(owner));
    if !own.exists() && fs::rename(folder, &own).is_ok() {
        return;
    }
    // It has a newer one, or a file is in use: this one is asked again the day it is wanted.
    if let Err(error) = Manifest::remove(folder) {
        log::warn!("{} keeps the manifest of {owner}: {error}", folder.display());
    }
}

/// The folder of a system under `emu/gamemedia`.
pub fn folder_of_system(system: &str) -> String {
    let is_kept = |letter: &char| letter.is_ascii_alphanumeric() || "_-".contains(*letter);
    let name: String = system.to_lowercase().chars().filter(is_kept).collect();
    if name.is_empty() { "unknown".to_owned() } else { name }
}

/// `game.nds.zip` is `game`, but `Super Mario Bros. 2.nes` keeps its number.
pub fn folder_name(name: &str) -> String {
    let stem = text::stem(name);
    let is_archive = [".zip", ".7z", ".rar"].contains(&text::suffix(name).to_lowercase().as_str());
    let stem = if is_archive && has_extension(stem) { text::stem(stem) } else { stem };
    let key = in_ascii(stem);
    if key.is_empty() { hashed(stem) } else { key }
}

/// `.nds` or `.32x`, but neither the `. 2` nor the `. Mario` of a title.
fn has_extension(name: &str) -> bool {
    let suffix = text::suffix(name).trim_start_matches('.');
    (2..=4).contains(&suffix.len())
        && suffix.chars().all(|letter| letter.is_ascii_alphanumeric())
        && suffix.chars().any(|letter| letter.is_ascii_alphabetic())
}

/// What the present editions call it: two suffixes off, whatever they are.
pub fn former_folder_name(name: &str) -> String {
    let key = in_ascii(text::stem(text::stem(name)));
    if key.is_empty() { "unnamed".to_owned() } else { key }
}

fn in_ascii(stem: &str) -> String {
    let plain = stem.nfkd().filter(char::is_ascii).collect::<String>().to_lowercase();
    let words = plain.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").chars().take(LONGEST_KEY).collect()
}

/// For a title without one Latin letter: they would all be `unnamed`.
fn hashed(stem: &str) -> String {
    let composed: String = stem.nfc().collect();
    let hash = Sha1::digest(composed.as_bytes());
    let digits: String = hash.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    format!("name-{digits}")
}

/// Makes a folder of this feature, under a player's folder that is there: an unplugged disk must not be made
/// anew on the system's.
pub fn create_folder(paths: &Paths, folder: &Path) -> io::Result<()> {
    fs::metadata(&paths.roots().data)?;
    fs::create_dir_all(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_a_game_keeps_its_name() {
        for (name, wanted, former) in [
            ("game.nds.zip", "game", "game"),
            ("Pokémon - Édition Rouge (France).gb", "pokemon-edition-rouge-france", ""),
            ("Super Mario Bros. 2.nes", "super-mario-bros-2", "super-mario-bros"),
            ("Dr. Mario.nes", "dr-mario", "dr"),
            // In an archive too, where only what looks like a second suffix goes.
            ("Super Mario Bros. 2.zip", "super-mario-bros-2", "super-mario-bros"),
            ("Dr. Mario.7z", "dr-mario", "dr"),
            ("game.32x.zip", "game", "game"),
            ("BLUS12345-Demo Name", "blus12345-demo-name", ""),
            ("ポケモン.gb", "name-c411c94a4696a5ff", "unnamed"),
        ] {
            assert_eq!(folder_name(name), wanted);
            assert_eq!(former_folder_name(name), if former.is_empty() { wanted } else { former });
        }
        assert_ne!(folder_name("ゼルダ.sfc"), folder_name("ポケモン.sfc"));
        assert_eq!(folder_of_system("PS1.old"), "ps1old");
        assert_eq!(folder_of_system("..."), "unknown");
    }
}
