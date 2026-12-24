//! Settings of one game, written in its emulator's own file before each start. Spec 04 §1.4.
//!
//! The original is `config/per-game/<system>/<game id>.json`: the emulator's file is made from it, so that
//! installing the emulator again loses nothing. What each option was before is there too, for the undo.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use platform::files;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{
    make_folder, pack_paths, presets,
    settings_text::{Entry, read_file, write_file},
};
use crate::{
    App, emulators,
    foundation::{
        PackId, SystemId,
        errors::Result,
        json_store::{JsonStore, Loaded},
        worker::Deadline,
    },
    library,
    packs::{self, GamePreset, LaunchPlan, Pack, PerGame, PlanKind, SettingsFormat},
};

/// The file as it was before GameCore, copied once.
const BACKUP: &str = ".bak-pergame";

/// Section, key, value.
type Settings = BTreeMap<String, Map<String, Value>>;

/// What GameCore holds for one game. The keys are in the order the Python edition writes them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    /// The emulator had no file for this game.
    #[serde(skip_serializing_if = "Option::is_none")]
    created_file: Option<bool>,
    /// The player took the preset off: it does not come back by itself.
    #[serde(skip_serializing_if = "is_false")]
    pub dismissed: bool,
    /// The game id, once its preset was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_applied: Option<String>,
    /// Before the first write. `null`: the option was absent.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    restore: BTreeMap<String, BTreeMap<String, Option<String>>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: Settings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(flatten)]
    others: Map<String, Value>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// One game whose emulator has settings by game.
pub struct Title {
    pack: Arc<Pack>,
    /// Names files: checked.
    pub id: String,
    file: PathBuf,
    format: SettingsFormat,
    record: JsonStore<Record>,
}

/// The pack of this system, read at each call: a correction of the catalogue needs no restart.
pub fn pack_of(app: &App, system: &SystemId) -> Option<Arc<Pack>> {
    packs::pack(app, &PackId::parse(&system.as_str().to_lowercase())?)
}

/// The settings by game of a pack that has them.
pub fn per_game(pack: &Pack) -> Option<&PerGame> {
    pack.per_game.as_ref().filter(|per_game| per_game.supported)
}

impl Title {
    /// `None`: no settings by game here, or nothing in the game says which one it is.
    pub fn of(app: &App, system: &SystemId, pack: &Arc<Pack>, rom: &Path) -> Result<Option<Self>> {
        let Some(tile) = library::find(app, system) else { return Ok(None) };
        match library::ids(app, &tile, rom).game_id {
            Some(id) => Self::named(app, system, pack, id),
            None => Ok(None),
        }
    }

    fn named(app: &App, system: &SystemId, pack: &Arc<Pack>, id: String) -> Result<Option<Self>> {
        let Some(PerGame { path: Some(path), format: Some(format), .. }) = per_game(pack) else {
            return Ok(None);
        };
        if !is_file_name(app, &id) {
            // It comes from a file the player downloaded.
            log::warn!("{system}: the game id {id:?} cannot name a file");
            return Ok(None);
        }
        let file = pack_paths::expand(app, pack, &path.replace("@GAMEID@", &id))?;
        let record = app.paths.per_game().join(system.as_str().to_lowercase()).join(format!("{id}.json"));
        Ok(Some(Self {
            pack: pack.clone(),
            id,
            file,
            format: *format,
            record: JsonStore::new(record, |_| {}),
        }))
    }

    pub fn preset(&self) -> Option<&GamePreset> {
        self.pack.per_game.as_ref()?.profiles.iter().find(|preset| preset.game_id == self.id)
    }

    /// Of the emulator. `None`: nobody knows.
    pub fn version(&self, app: &App) -> Option<String> {
        emulators::installed_version(app, &self.pack)
    }

    /// A damaged one is a game without settings.
    pub fn record(&self) -> Arc<Record> {
        if self.has_no_folder() { Arc::default() } else { self.record.read() }
    }

    /// No game of this console has a record yet. Its store would take that for an unplugged disk, which takes
    /// `config/` away too.
    fn has_no_folder(&self) -> bool {
        let mut folders = self.record.path().ancestors().skip(1);
        let is_there = |folder: Option<&Path>| folder.is_some_and(Path::is_dir);
        !is_there(folders.next()) && is_there(folders.nth(1))
    }

    /// An empty one is no file.
    fn save(&self, record: Record) -> Result<()> {
        if record.settings.is_empty() && !record.dismissed {
            return match fs::remove_file(self.record.path()) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            };
        }
        if let Some(folder) = self.record.path().parent() {
            if let Some(per_game) = folder.parent() {
                make_folder(per_game)?;
            }
            make_folder(folder)?;
        }
        self.record.change(|kept| {
            *kept = record;
            Ok(())
        })
    }

    fn known(&self) -> Result<Record> {
        if self.has_no_folder() {
            return Ok(Record::default());
        }
        match self.record.load() {
            Loaded::Good(record) => Ok((*record).clone()),
            Loaded::Missing => Ok(Record::default()),
            // Broken: put aside by the next write. Held by another program: that write refuses.
            Loaded::Unreadable(why) => {
                log::warn!("{}: {why}", self.record.path().display());
                Ok(Record::default())
            }
        }
    }

    /// Takes the preset once, unless the player refused it or his emulator is too old for it.
    fn with_preset(&self, app: &App, mut record: Record) -> Record {
        let Some(preset) = self.preset() else { return record };
        if record.dismissed || record.profile_applied.as_ref() == Some(&self.id) {
            return record;
        }
        let version = self.version(app);
        if !presets::is_in_range(&preset.emulator, version.as_deref()) {
            log::info!("{} is {version:?}, too old for the settings of {}", self.pack.label, preset.label);
            return record;
        }
        for (section, options) in &preset.settings {
            record.settings.entry(section.clone()).or_default().extend(options.clone());
        }
        record.source = Some("profile".to_owned());
        record.profile_applied = Some(self.id.clone());
        record
    }

    /// Writes the settings where the emulator reads them.
    pub fn apply(&self, app: &App, deadline: &Deadline) -> Result<()> {
        let _alone = packs::settings_alone(app);
        let known = self.known()?;
        let mut record = self.with_preset(app, known.clone());
        let found = read_file(&self.file)?;
        let mut text = found.clone().unwrap_or_default();
        for (section, key, value) in options(&record.settings) {
            let (entry, wanted) = (self.entry(section, key), spelled(value));
            let current = entry.read(&text).map(|value| value.trim_end().to_owned());
            if current.as_deref() == Some(&wanted) {
                continue;
            }
            text = entry.write(&text, Some(&wanted));
            // Once: a later pass finds GameCore's own value there.
            record.restore.entry(section.clone()).or_default().entry(key.clone()).or_insert(current);
        }
        let is_changed = found.as_deref().unwrap_or_default() != text;
        if is_changed {
            record.created_file.get_or_insert(found.is_none());
        }
        if record == known && !is_changed {
            return Ok(());
        }
        let write = || {
            // First: a power cut between the two must leave what the options were.
            self.save(record)?;
            if is_changed {
                if found.is_some() {
                    self.back_up()?;
                }
                write_file(&self.file, &text)?;
            }
            Ok(())
        };
        deadline.commit(write).unwrap_or_else(|| Err(anyhow::anyhow!("too late for this start").into()))
    }

    fn back_up(&self) -> Result<()> {
        let mut backup = self.file.clone().into_os_string();
        backup.push(BACKUP);
        let backup = PathBuf::from(backup);
        if !backup.exists() {
            files::write_atomically(&backup, &files::read_shared(&self.file)?)?;
        }
        Ok(())
    }

    /// Takes the preset off, for good: every option goes back to what it was.
    pub fn dismiss(&self, app: &App) -> Result<()> {
        let _alone = packs::settings_alone(app);
        let record = self.known()?;
        if let Some(found) = read_file(&self.file)? {
            let mut text = found.clone();
            for (section, options) in &record.restore {
                for (key, before) in options {
                    text = self.entry(section, key).write(&text, before.as_deref());
                }
            }
            if record.created_file == Some(true) && !holds_settings(&text) {
                fs::remove_file(&self.file)?;
            } else if text != found {
                write_file(&self.file, &text)?;
            }
        }
        self.save(Record { dismissed: true, others: record.others, ..Record::default() })
    }

    /// The inverse, so that taking it off can be tried.
    pub fn bring_back(&self, app: &App, deadline: &Deadline) -> Result<()> {
        self.save(Record { dismissed: false, ..self.known()? })?;
        self.apply(app, deadline)
    }

    fn entry<'a>(&self, section: &'a str, key: &'a str) -> Entry<'a> {
        Entry { format: self.format, section: Some(section), key }
    }
}

fn is_file_name(app: &App, id: &str) -> bool {
    id.starts_with(|first: char| first.is_ascii_alphanumeric())
        && id.chars().all(|sign| sign.is_ascii_alphanumeric() || "._-".contains(sign))
        // `CON` and its like on Windows.
        && app.machine.programs.safe_file_name(id) == id
}

fn options(settings: &Settings) -> impl Iterator<Item = (&String, &String, &Value)> {
    settings
        .iter()
        .flat_map(|(section, options)| options.iter().map(move |(key, value)| (section, key, value)))
}

/// As the emulators write it: `true`, not `True`, and no quotes.
fn spelled(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// Whether somebody would miss this file: more than comments and empty sections.
fn holds_settings(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| {
        !(line.is_empty()
            || line.starts_with(['#', ';'])
            || (line.starts_with('[') && line.ends_with(']'))
            || line.ends_with(':'))
    })
}

/// Writes the settings kept for this game where its emulator reads them. Blocks.
pub fn apply_game_settings(app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<()> {
    let (PlanKind::Game, Some(pack), Some(rom)) = (plan.kind, &plan.pack, &plan.rom) else { return Ok(()) };
    if per_game(pack).is_none() {
        return Ok(());
    }
    match Title::of(app, &plan.game.system_id, pack, rom)? {
        Some(title) => title.apply(app, deadline),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
