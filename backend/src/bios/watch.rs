//! When the folder is looked at, what is remembered of it, what the TV is told.
//!
//! Looked at when what it holds, the consoles on the grid or the version of GameCore changed since the last
//! look, also with a restart in between. Never while a game is on: a firmware install and the settings of an
//! emulator do not go with one.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use jiff::ZonedDateTime;
use platform::{Os, files};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::{
    identify::Table,
    intake::{self, Dropped, Limits},
    place::{InstallFirmware, Outcome, Pass, Row, arcade_sets},
};
use crate::{
    App,
    foundation::{
        errors::Result,
        events::{Event, FiledBios},
        worker::Slow,
    },
    launch,
    packs::{self, Pack},
};

/// Two looks that agree mean that the copy is over: 5 to 10 s after its last byte.
const POLL: Duration = Duration::from_secs(5);
/// Then twice as long each time: a damaged file stays damaged.
const RETRY: Duration = Duration::from_secs(600);
const MAX_DOUBLINGS: u32 = 5;
/// Zips of 4 GB, and firmwares.
const LIMIT: Duration = Duration::from_secs(3600);

const README_TEXT: &str = "\
GameCore: BIOS, firmware and key files
=======================================

Copy the files of your own consoles here: loose files, folders or zips.
GameCore recognises them by their content and puts each one where its
emulator reads it. PlayStation 3 and Switch firmwares are installed too.

What you copy here is never changed, moved or deleted. Keep it: a console
you add later takes its files from here.

On the TV, Settings, BIOS says what was filed, what was not recognised and
what each console still lacks.

GameCore never downloads any of these files and never says where to find them.
";

/// `config/bios-folder.json`.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Memory {
    pub signature: String,
    pub rows: Vec<Row>,
    /// The hash of what was put at each place. Without it, a DS firmware the emulator wrote into would be
    /// offered for replacement.
    pub filed: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installing: String,
    /// The server that wrote it, when it installs a firmware.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
}

impl Memory {
    /// Each field by itself: a broken one costs one more look, never the rest.
    pub fn read(path: &Path) -> Self {
        let json = files::read_shared(path).ok().and_then(|text| serde_json::from_slice(&text).ok());
        let mut json: Value = json.unwrap_or_default();
        Self {
            signature: field(&mut json, "signature"),
            rows: field(&mut json, "rows"),
            filed: field(&mut json, "filed"),
            installing: field(&mut json, "installing"),
            run: field(&mut json, "run"),
        }
    }

    fn write(&self, path: &Path) -> Result<()> {
        Ok(files::write_atomically(path, &serde_json::to_vec_pretty(self)?)?)
    }

    /// The console whose firmware a power cut or a restart interrupted.
    fn interrupted(&self, run: &str) -> String {
        if self.run == run { String::new() } else { self.installing.clone() }
    }
}

fn field<T: DeserializeOwned + Default>(json: &mut Value, name: &str) -> T {
    let value = json.get_mut(name).map(Value::take);
    value.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default()
}

pub fn memory_file(app: &App) -> PathBuf {
    app.paths.config_file("bios-folder.json")
}

/// The part of the feature's state the routes and the launch ask about.
pub struct Folder {
    /// Dropped files the player prefers to the one in place.
    pub chosen: Mutex<BTreeSet<String>>,
    /// The console whose firmware goes in now, or nothing.
    pub installing: Mutex<String>,
    /// This run of the server.
    run: String,
}

impl Default for Folder {
    fn default() -> Self {
        let run = format!("{}-{}", std::process::id(), ZonedDateTime::now().timestamp().as_nanosecond());
        Self { chosen: Mutex::default(), installing: Mutex::default(), run }
    }
}

impl Folder {
    pub fn installing(&self) -> String {
        self.installing.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// What was filed since the last look, and how many files want one from the player.
#[derive(Debug, PartialEq, Eq)]
pub struct News {
    pub filed: Vec<(String, String)>,
    pub attention: usize,
}

impl News {
    fn of(rows: &[Row], before: &[Row]) -> Self {
        let was_said =
            |row: &&Row| before.iter().any(|old| old.file == row.file && old.outcome == row.outcome);
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        Self {
            filed: rows
                .iter()
                .filter(|row| matches!(row.outcome, Outcome::Filed | Outcome::Replaced))
                .map(|row| (text(&row.label), text(&row.system_label)))
                .collect(),
            attention: rows
                .iter()
                .filter(|row| matches!(row.outcome, Outcome::Unknown | Outcome::Kept | Outcome::Failed))
                .filter(|row| !was_said(row))
                .count(),
        }
    }
}

/// What it remembers between two looks.
pub struct Watcher {
    pub table: Table,
    pub limits: Limits,
    pub install: Box<InstallFirmware>,
    pub is_game_on: Box<dyn Fn(&App) -> bool + Send + Sync>,
    /// Whether another program still writes this file.
    pub is_held: fn(&App, &Path) -> bool,
    previous: Option<String>,
    looked_at: Option<Instant>,
    retries: u32,
    is_first: bool,
    /// Held until a screen is there to show it.
    pub news: Vec<News>,
}

impl Default for Watcher {
    fn default() -> Self {
        Self {
            table: Table::shipped(),
            limits: Limits::default(),
            // `packs` refuses a pack that names how, until this version has one.
            install: Box::new(|_, _, _, _| {
                Ok((Outcome::Failed, "This console's pack cannot install a firmware.".into()))
            }),
            is_game_on: Box::new(|app| {
                launch::screen_taken(app) || !launch::session(app).background.is_empty()
            }),
            is_held: |app, file| app.machine.programs.is_being_written(file),
            previous: None,
            looked_at: None,
            retries: 0,
            is_first: true,
            news: Vec::new(),
        }
    }
}

/// The packs, and the ids of the consoles on the grid.
pub struct Grid {
    pub packs: BTreeMap<String, Arc<Pack>>,
    pub live: BTreeSet<String>,
}

impl Grid {
    pub fn read(app: &App) -> Result<Self> {
        let packs = packs::every_pack(app)?.into_iter().map(|listed| listed.pack);
        let tiles = packs::tiles(app)?;
        let consoles = tiles.iter().filter(|tile| tile.kind.as_deref() != Some("app"));
        Ok(Self {
            packs: packs.map(|pack| (pack.id.as_str().to_owned(), pack)).collect(),
            live: consoles.map(|tile| tile.id.as_str().to_owned()).collect(),
        })
    }
}

impl Watcher {
    /// One comparison, and a look when something changed and is done changing. Blocks.
    pub fn poll(&mut self, app: &App, grid: &Grid, now: Instant) -> Result<()> {
        if (self.is_game_on)(app) {
            return Ok(());
        }
        let folder = app.paths.bios();
        let dropped = intake::listing(&folder, &self.limits);
        let signature = signature(&app.config.version, &grid.live, &dropped);
        let is_settled = self.previous.as_ref() == Some(&signature);
        self.previous = Some(signature.clone());
        if !is_settled {
            return Ok(());
        }
        let memory = Memory::read(&memory_file(app));
        if !self.is_due(app, &signature, &memory, now) {
            self.is_first = false;
            return Ok(());
        }
        // Explorer gives a file its full size before its content: only its lock says that the copy goes on.
        if dropped.iter().any(|(file, ..)| (self.is_held)(app, &folder.join(file))) {
            return Ok(());
        }
        let Some(rows) = self.look(app, grid, &dropped)? else { return Ok(()) };
        let is_same = signature == memory.signature;
        self.retries = if is_same { (self.retries + 1).min(MAX_DOUBLINGS) } else { 0 };
        self.is_first = false;
        self.looked_at = Some(now);
        let news = News::of(&rows, &memory.rows);
        if !news.filed.is_empty() || news.attention > 0 {
            self.news.push(news);
        }
        Ok(())
    }

    fn tell(&mut self, app: &App) {
        if !app.events.has_clients() {
            return;
        }
        for news in self.news.drain(..) {
            let filed = news.filed.into_iter().map(|(label, system)| FiledBios { label, system });
            app.events.send(&Event::BiosFiled { filed: filed.collect(), attention: news.attention });
        }
    }

    fn is_due(&self, app: &App, signature: &str, memory: &Memory, now: Instant) -> bool {
        if !app.bios.folder.chosen.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            || signature != memory.signature
        {
            return true;
        }
        // An emulator that was removed with its data came back.
        let is_gone = |row: &Row| {
            matches!(row.outcome, Outcome::Filed | Outcome::Replaced | Outcome::Same)
                && row.dest.as_ref().is_some_and(|dest| !Path::new(dest).exists())
        };
        if self.is_first && memory.rows.iter().any(is_gone) {
            return true;
        }
        let wait = RETRY * 2_u32.pow(self.retries);
        self.looked_at.is_none_or(|at| now.saturating_duration_since(at) > wait)
            && memory.rows.iter().any(|row| row.outcome == Outcome::Failed)
    }

    /// One pass over the folder. The rows are saved too. `None`: a game has started.
    pub fn look(&mut self, app: &App, grid: &Grid, dropped: &[Dropped]) -> Result<Option<Vec<Row>>> {
        let (folder, path) = (app.paths.bios(), memory_file(app));
        let state = &app.bios.folder;
        let memory = Memory::read(&path);
        let work = folder.join(".work");
        // A power cut leaves one.
        remove(&work)?;
        self.table.sets = arcade_sets(&grid.packs);
        let chosen = state.chosen.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let is_game_on = &self.is_game_on;
        let tell = |system: &str, filed: &BTreeMap<String, String>| {
            // First: from here on its games are refused.
            system.clone_into(&mut state.installing.lock().unwrap_or_else(PoisonError::into_inner));
            if !system.is_empty() && is_game_on(app) {
                return Ok(false);
            }
            let memory = Memory {
                signature: String::new(),
                rows: memory.rows.clone(),
                filed: filed.clone(),
                installing: system.to_owned(),
                run: state.run.clone(),
            };
            memory.write(&path).map(|()| true)
        };
        let stamp = ZonedDateTime::now().strftime("%Y%m%d-%H%M%S").to_string();
        let mut pass = Pass {
            app,
            packs: &grid.packs,
            table: &self.table,
            live: &grid.live,
            set_aside: folder.join(".replaced").join(stamp),
            chosen: chosen.clone(),
            filed: memory.filed.clone(),
            install: &*self.install,
            interrupted: memory.interrupted(&state.run),
            tell: &tell,
            written: HashMap::new(),
        };
        let (found, rest) = intake::recognise(&folder, dropped, &work, &self.table, &self.limits);
        let placed = pass.place_all(&found);
        let filed = std::mem::take(&mut pass.filed);
        state.installing.lock().unwrap_or_else(PoisonError::into_inner).clear();
        remove(&work)?;
        let Some(mut rows) = placed? else { return Ok(None) };
        rows.extend(rest);
        state.chosen.lock().unwrap_or_else(PoisonError::into_inner).retain(|file| !chosen.contains(file));
        let signature = signature(&app.config.version, &grid.live, dropped);
        Memory { signature, rows: rows.clone(), filed, ..Memory::default() }.write(&path)?;
        for row in &rows {
            log::info!("bios folder: {}: {:?} {}", row.file, row.outcome, row.reason);
        }
        Ok(Some(rows))
    }
}

fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// As the present editions write it: the first start after a migration does not look again for nothing. A
/// name with an accent, which they escape, costs one look.
fn signature(version: &str, live: &BTreeSet<String>, dropped: &[Dropped]) -> String {
    let text = |text: &str| Value::from(text).to_string();
    let live: Vec<String> = live.iter().map(|id| text(id)).collect();
    let files: Vec<String> =
        dropped.iter().map(|(file, size, time)| format!("[{}, {size}, {time}]", text(file))).collect();
    format!("[{}, [{}], [{}]]", text(version), live.join(", "), files.join(", "))
}

/// Makes the folder and tells the player what it is for.
pub fn prepare_folder(app: &App) -> Result<()> {
    let folder = app.paths.bios();
    if !folder.is_dir() {
        fs::create_dir(&folder)?;
    }
    let readme = folder.join(intake::README);
    if !readme.exists() {
        let text = match app.machine.capabilities.system {
            Os::Linux => README_TEXT.to_owned(),
            Os::Windows => README_TEXT.replace('\n', "\r\n"),
        };
        files::write_atomically(&readme, text.as_bytes())?;
    }
    Ok(())
}

/// Watches the folder for as long as the server runs.
pub async fn run(app: App) {
    let mut watcher = Some(Watcher::default());
    let mut last_error = String::new();
    loop {
        let (of_worker, mut own) = (app.clone(), watcher.take().unwrap_or_default());
        let work = move || {
            let polled = (|| {
                if !(own.is_game_on)(&of_worker) {
                    prepare_folder(&of_worker)?;
                    own.poll(&of_worker, &Grid::read(&of_worker)?, Instant::now())?;
                }
                Ok(())
            })();
            Ok::<_, crate::foundation::Error>((own, polled))
        };
        let mut wait = POLL;
        // A look may unpack 4 GB: it does not go with an install.
        let polled = match app.workers.run_slow(Slow::Installs, LIMIT, work).await {
            Ok((own, polled)) => {
                watcher = Some(own);
                polled
            }
            Err(error) => Err(error),
        };
        if let Err(error) = polled {
            // A full disk, most likely. Said once.
            let words = error.words();
            if words != last_error {
                log::error!("bios folder: the look failed, trying again: {words}");
                last_error = words;
            }
            wait = POLL * 12;
        }
        if let Some(watcher) = &mut watcher {
            watcher.tell(&app);
        }
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests;
