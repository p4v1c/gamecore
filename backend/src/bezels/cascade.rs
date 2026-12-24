//! Which bezel belongs to a game: its own, its console's, its system's.

use std::{
    fs,
    path::{Path, PathBuf},
};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;

use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, text},
    library::{normalize, title_in},
    packs::{self, TileConsole},
};

/// The choice that draws nothing.
pub const OFF: &str = "off";
/// As Python's `quote`: names of games are full of blanks, brackets and apostrophes.
const IN_AN_ADDRESS: &AsciiSet = &NON_ALPHANUMERIC.remove(b'_').remove(b'.').remove(b'-').remove(b'~');

/// The same for every dump of a game. `None` when nothing is left of the name: all such games would share it.
pub fn identity(file_name: &str) -> Option<String> {
    Some(normalize(&title_in(file_name))).filter(|identity| !identity.is_empty())
}

/// Which step of the cascade answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// The player wants nothing drawn, not even the declared bars: not the same as `None`.
    Off,
    /// Named by the player.
    Chosen,
    Game,
    Console,
    System,
    /// No picture: black bars around the hole of `overlays.json`.
    Declared,
    None,
}

/// The bezels of one system on this PC.
pub struct Shelf {
    folder: PathBuf,
    system: SystemId,
    /// Those the pack declares. Most have none: one emulator, one console.
    pub consoles: Vec<TileConsole>,
}

/// A bezel the options page may offer. Only one that exists: from the sofa, an entry that does nothing looks
/// like a setting that was not saved.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Offered {
    pub id: String,
    label: String,
    level: Level,
    asset: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    console: Option<String>,
}

impl Shelf {
    /// Blocks.
    ///
    /// # Errors
    /// The consoles cannot be known: `systems.json` is unreadable.
    pub fn open(app: &App, system: &SystemId) -> Result<Self> {
        let tiles = packs::tiles(app)?;
        let consoles = tiles.iter().find(|tile| tile.id == *system).and_then(|tile| tile.consoles.clone());
        Ok(Self::new(app, system, consoles.unwrap_or_default()))
    }

    /// The same for a launch, which goes on without the step of the console.
    pub fn open_anyway(app: &App, system: &SystemId) -> Self {
        Self::open(app, system).unwrap_or_else(|error| {
            log::warn!("the consoles of {system} are not known: {}", error.words());
            Self::new(app, system, Vec::new())
        })
    }

    pub fn new(app: &App, system: &SystemId, mut consoles: Vec<TileConsole>) -> Self {
        // It becomes a file name.
        consoles.retain(|console| SystemId::parse(&console.id).is_some());
        Self { folder: app.paths.overlays(), system: system.clone(), consoles }
    }

    pub fn system_png(&self) -> PathBuf {
        self.folder.join(format!("{}.png", self.system))
    }

    /// Beside the system's, not in the folder of its games.
    ///
    /// # Errors
    /// 404 for a console the pack does not declare: nothing would ever look for that file.
    pub fn console_png(&self, console: &str) -> Result<PathBuf> {
        let is_declared = self.consoles.iter().any(|known| known.id == console);
        if !is_declared {
            return Err(Error::not_found("No such console for this system"));
        }
        Ok(self.folder.join(format!("{}.{console}.png", self.system)))
    }

    pub fn games_folder(&self) -> PathBuf {
        self.folder.join(self.system.as_str())
    }

    /// By the extension. One that several consoles share, or none claims, says nothing.
    pub fn console_of(&self, rom: Option<&str>) -> Option<&TileConsole> {
        let wanted = format!("*{}", text::suffix(rom?).to_lowercase());
        let is_claimed =
            |console: &&TileConsole| console.extensions.iter().any(|one| one.to_lowercase() == wanted);
        let mut found = self.consoles.iter().filter(is_claimed);
        found.next().filter(|_| wanted != "*" && found.next().is_none())
    }

    /// The bezel of the pack whose name says the same game. The first by name when there are two.
    fn game_png(&self, name: &str) -> Option<PathBuf> {
        let wanted = identity(name)?;
        // A pack is some thousand files, read once per launch.
        let files = fs::read_dir(self.games_folder()).ok()?.flatten().map(|entry| entry.path());
        let is_the_one = |file: &PathBuf| {
            let name = name_of(file);
            text::suffix(&name).eq_ignore_ascii_case(".png")
                && identity(&name).as_ref() == Some(&wanted)
                && file.is_file()
        };
        files.filter(is_the_one).min()
    }

    fn existing_console_png(&self, console: &str) -> Option<PathBuf> {
        self.console_png(console).ok().filter(|file| file.is_file())
    }

    fn chosen(&self, choice: &str) -> Option<PathBuf> {
        let consoles = self.consoles.iter().filter_map(|console| self.console_png(&console.id).ok());
        let mut alone = consoles.chain([self.system_png()]);
        alone.find(|file| name_of(file) == choice && file.is_file()).or_else(|| self.game_png(choice))
    }

    pub fn find(&self, rom: Option<&str>, choice: Option<&str>) -> (Level, Option<PathBuf>) {
        if choice == Some(OFF) {
            return (Level::Off, None);
        }
        // One that is gone falls through: a pack may be removed under a choice that names it.
        let chosen = || choice.and_then(|choice| self.chosen(choice));
        let of_console = || self.existing_console_png(&self.console_of(rom)?.id);
        let of_system = || Some(self.system_png()).filter(|file| file.is_file());
        if let Some(file) = chosen() {
            (Level::Chosen, Some(file))
        } else if let Some(file) = rom.and_then(|rom| self.game_png(rom)) {
            (Level::Game, Some(file))
        } else if let Some(file) = of_console() {
            (Level::Console, Some(file))
        } else if let Some(file) = of_system() {
            (Level::System, Some(file))
        } else {
            (Level::None, None)
        }
    }

    /// The best first.
    pub fn offered(&self, rom: Option<&str>) -> Vec<Offered> {
        let mut offered = Vec::new();
        let mut offer = |file: PathBuf, label: Option<&str>, level, console| {
            let id = name_of(&file);
            let label = label.unwrap_or(text::stem(&id)).to_owned();
            offered.push(Offered { asset: self.address(&file), label, level, console, id });
        };
        if let Some(file) = rom.and_then(|rom| self.game_png(rom)) {
            offer(file, None, Level::Game, None);
        }
        // Not the other consoles of the pack: their picture has another shape.
        if let Some(console) = self.console_of(rom)
            && let Some(file) = self.existing_console_png(&console.id)
        {
            offer(file, Some(label_of(console)), Level::Console, Some(console.id.clone()));
        }
        if self.system_png().is_file() {
            offer(self.system_png(), Some(self.system.as_str()), Level::System, None);
        }
        offered
    }

    /// Where the server gives the file, every part encoded.
    pub fn address(&self, file: &Path) -> String {
        let inside = file.strip_prefix(&self.folder).unwrap_or(file);
        let parts = inside.iter().map(|part| {
            let part = part.to_string_lossy();
            utf8_percent_encode(&part, IN_AN_ADDRESS).to_string()
        });
        format!("/assets/overlays/{}", parts.collect::<Vec<_>>().join("/"))
    }
}

pub fn label_of(console: &TileConsole) -> &str {
    if console.label.is_empty() { &console.id } else { &console.label }
}

pub fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
