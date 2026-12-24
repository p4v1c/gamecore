//! Which console of ScreenScraper a game is of. Their list says it, not a table of ours.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use platform::files;
use serde::Deserialize;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::client;
use crate::{
    App,
    foundation::text,
    media::{
        game::{Game, create_folder},
        manifest::{taken, text_of},
    },
};

const FILE: &str = "systems.json";
/// An empty list is a refusal, or a network that is not there yet.
const ASK_AGAIN: Duration = Duration::from_secs(300);
/// A few consoles share an extension; more, and it says nothing.
const TELLING: usize = 3;
const MOST: usize = 4;

/// The list as it is used. The whole of it has 4 MB.
#[derive(Default)]
struct List {
    by_name: HashMap<String, u32>,
    by_extension: HashMap<String, Vec<u32>>,
    /// The name of LaunchBox for some of them.
    launchbox: HashMap<u32, String>,
}

#[derive(Default)]
pub struct Consoles(Mutex<Option<(Instant, Arc<List>)>>);

#[derive(Deserialize)]
struct Row {
    id: Value,
    #[serde(default)]
    noms: Option<HashMap<String, Value>>,
    #[serde(default)]
    extensions: Value,
}

/// What the consoles of one game are.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Candidates {
    pub ids: Vec<u32>,
    pub launchbox: Option<String>,
    /// Without the list nobody can say that a game is unknown.
    pub is_list_empty: bool,
}

/// Blocks, and may ask for the list.
pub fn consoles_for(app: &App, game: &Game) -> Candidates {
    let list = list(app);
    let suffix = text::suffix(&game.name).to_lowercase();
    let by_extension = list.by_extension.get(suffix.trim_start_matches('.')).cloned().unwrap_or_default();
    let named = named(&list, game);
    let first = named.first().or(by_extension.first()).copied();
    let is_telling = (1..=TELLING).contains(&by_extension.len());
    let telling = if is_telling { by_extension.clone() } else { Vec::new() };
    let mut ids: Vec<u32> = Vec::new();
    for id in telling.into_iter().chain(first).chain(named).chain(by_extension) {
        if !ids.contains(&id) && ids.len() < MOST {
            ids.push(id);
        }
    }
    let launchbox = first.and_then(|id| list.launchbox.get(&id).cloned());
    Candidates { ids, launchbox, is_list_empty: list.by_name.is_empty() }
}

/// By the names the pack gives, else by the name of the system, else by the folder of the game.
fn named(list: &List, game: &Game) -> Vec<u32> {
    let find = |name: &str| list.by_name.get(&simplified(name)).copied();
    let names = game.scraper().media_alias;
    let found: Vec<u32> = if names.is_empty() {
        without_pack(&game.system).iter().filter_map(|name| find(name)).collect()
    } else {
        names.iter().filter_map(|name| find(name)).collect()
    };
    if !found.is_empty() {
        return found;
    }
    let folder = game.rom.as_deref().and_then(|rom| rom.parent()).and_then(|folder| folder.file_name());
    folder.and_then(|folder| find(&folder.to_string_lossy())).into_iter().collect()
}

/// Short names their list does not know, for a tile whose pack is gone.
fn without_pack(system: &str) -> [&str; 1] {
    [match system {
        "vita3k" => "vita",
        "yuzu" | "citron" => "switch",
        "citra" => "3ds",
        "desmume" => "nds",
        "mupen64plus" => "nintendo 64",
        "xemu" => "xbox",
        "flycast" => "dreamcast",
        "mednafen" | "psx" | "ps1" => "playstation",
        "snes9x" => "super nintendo",
        "mesen" => "nes",
        "arcade" | "fbneo" | "fba" | "mame4all" => "mame",
        "mastersys" => "master system",
        "virtualboy" => "virtual boy",
        "segacd" => "mega cd",
        "x360" => "xbox 360",
        "xone" => "xbox one",
        "gc" => "gamecube",
        system => system,
    }]
}

fn simplified(name: &str) -> String {
    let plain = name.nfkd().filter(char::is_ascii).collect::<String>().to_lowercase();
    let words = plain.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

fn list(app: &App) -> Arc<List> {
    let mut kept = app.media.consoles.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((asked, list)) = kept.as_ref()
        && (!list.by_name.is_empty() || asked.elapsed() < ASK_AGAIN)
    {
        return Arc::clone(list);
    }
    let list = Arc::new(List::from(rows(app)));
    *kept = Some((Instant::now(), Arc::clone(&list)));
    list
}

/// From the disk, else from the server.
fn rows(app: &App) -> Vec<Value> {
    let path = app.paths.media().join(FILE);
    let known = files::read_shared(&path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    if let Some(Value::Array(rows)) = known.map(|mut known| taken(&mut known, "/systemes"))
        && !rows.is_empty()
    {
        return rows;
    }
    if !client::is_configured(app) {
        return Vec::new();
    }
    let answer = client::call(app, "systemesListe.php", &[]);
    let rows = match answer {
        Ok(Some(mut answer)) => taken(&mut answer, "/response/systemes"),
        Ok(None) => Value::Null,
        Err(error) => {
            log::warn!("the list of consoles of ScreenScraper did not load: {error}");
            Value::Null
        }
    };
    let Value::Array(rows) = rows else { return Vec::new() };
    let content = json!({"fetched_at": text::utc_text(jiff::Timestamp::now()), "systemes": rows});
    let written = create_folder(&app.paths, &app.paths.media())
        .and_then(|()| files::write_atomically(&path, content.to_string().as_bytes()));
    if let Err(error) = written {
        log::warn!("the list of consoles is not kept: {error}");
    }
    rows
}

impl From<Vec<Value>> for List {
    fn from(rows: Vec<Value>) -> Self {
        let rows = rows.into_iter().filter_map(|row| serde_json::from_value::<Row>(row).ok());
        let rows: Vec<(u32, Row)> =
            rows.filter_map(|row| Some((text_of(&row.id).trim().parse().ok()?, row))).collect();
        let mut list = Self::default();
        let name = |row: &Row, key: &str| {
            row.noms.as_ref().and_then(|names| names.get(key)).map(text_of).unwrap_or_default()
        };
        // Its own names, then short ones, then families: fifty arcade boards are "arcade" at LaunchBox.
        for keys in [
            &["nom_eu", "nom_us"][..],
            &["nom_recalbox", "nom_retropie"],
            &["nom_launchbox", "nom_hyperspin", "noms_commun"],
        ] {
            for (id, row) in &rows {
                for alias in
                    keys.iter().flat_map(|key| name(row, key).split(',').map(simplified).collect::<Vec<_>>())
                {
                    if !alias.is_empty() {
                        list.by_name.entry(alias).or_insert(*id);
                    }
                }
            }
        }
        for (id, row) in &rows {
            for extension in text_of(&row.extensions).split(',') {
                let extension = extension.trim().to_lowercase();
                let extension = extension.trim_start_matches('.');
                if !extension.is_empty() {
                    list.by_extension.entry(extension.to_owned()).or_default().push(*id);
                }
            }
            let launchbox = name(row, "nom_launchbox");
            if !launchbox.is_empty() {
                list.launchbox.insert(*id, launchbox);
            }
        }
        list
    }
}
