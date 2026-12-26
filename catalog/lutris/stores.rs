//! The games Steam, Epic and GOG have installed on a PC with Windows, from their own records.

mod vdf;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{MAIN_SEPARATOR_STR, Path, PathBuf},
};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use platform::{Hive, Installers, files, split_words};
use serde_json::Value;

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const EPIC: [&str; 5] = ["Epic", "EpicGamesLauncher", "Data", "Manifests", ""];
/// Steamworks Common Redistributables.
const NO_GAME: &str = "228980";
/// Of `StateFlags`.
const FULLY_INSTALLED: u32 = 4;
const WORD: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Game {
    /// `steam:620`
    pub id: String,
    pub name: String,
    /// What starts it. GOG: `program` does.
    pub url: String,
    /// Its processes run from here.
    pub folder: PathBuf,
    /// Being updated, or on a drive that is not plugged in.
    pub is_ready: bool,
    pub program: Option<Program>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
    pub folder: PathBuf,
}

#[derive(Debug, Default)]
pub struct Store {
    pub games: Vec<Game>,
    /// `false`: something could not be read, so nothing may be said to be gone.
    pub is_whole: bool,
}

/// Those that can be read here, by the name their ids begin with.
pub fn every_store(installers: &dyn Installers) -> BTreeMap<&'static str, Store> {
    let mut stores = BTreeMap::new();
    if let Ok(entries) = gog_entries(installers) {
        stores.insert("gog", gog(&entries));
    }
    let steam = installers.value(Hive::User, crate::packs::code::steam::hooks::client::KEY, "SteamPath");
    if let Some(folder) = steam.map(PathBuf::from).filter(|folder| folder.join("steam.exe").is_file()) {
        stores.insert("steam", steam_games(&folder));
    }
    let data = env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    let records = data.join(EPIC.iter().collect::<PathBuf>());
    if records.is_dir() {
        stores.insert("epic", epic(&records));
    }
    stores
}

pub fn find(installers: &dyn Installers, id: &str) -> Option<Game> {
    every_store(installers).into_values().flat_map(|store| store.games).find(|game| game.id == id)
}

/// On a drive that is not there now: nothing can be said of the game.
pub fn is_unplugged(folder: &Path) -> bool {
    let text = folder.to_string_lossy();
    let drive = text.get(..2).filter(|drive| drive.ends_with(':'));
    drive.is_some_and(|drive| !Path::new(&format!("{drive}\\")).exists())
}

/// The records of a folder. An error is not an empty folder: every game would be gone.
fn records(folder: &Path, start: &str, end: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with(start) && name.ends_with(end) {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

fn steam_games(steam: &Path) -> Store {
    let mut store = Store { games: Vec::new(), is_whole: true };
    let mut folders = vec![steam.to_owned()];
    match vdf::read(&steam.join("steamapps").join("libraryfolders.vdf")) {
        Some(listed) => {
            folders.extend(
                listed.get("libraryfolders").into_iter().flat_map(vdf::Node::children).filter_map(|folder| {
                    folder.text("path").filter(|path| !path.is_empty()).map(PathBuf::from)
                }),
            )
        }
        None => store.is_whole = false,
    }
    let (mut seen, mut ids) = (BTreeSet::new(), BTreeSet::new());
    for folder in folders {
        if !seen.insert(folder.to_string_lossy().replace('/', r"\").to_lowercase()) {
            continue;
        }
        let apps = folder.join("steamapps");
        // A drive that is not plugged in.
        let Ok(manifests) = records(&apps, "appmanifest_", ".acf") else {
            store.is_whole = false;
            continue;
        };
        for manifest in manifests {
            let app = vdf::read(&manifest);
            let app = app.as_ref().and_then(|app| app.get("appstate"));
            let told = app.and_then(|app| {
                let state = app.text("stateflags").unwrap_or("0").parse::<u32>().ok()?;
                Some((app.text("appid")?, app.text("name")?, app.text("installdir")?, state))
            });
            let Some((id, name, folder, state)) = told else {
                store.is_whole = false;
                continue;
            };
            let folder = apps.join("common").join(folder);
            let is_number = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
            if is_number && id != NO_GAME && folder.is_dir() && ids.insert(id.to_owned()) {
                store.games.push(Game {
                    id: format!("steam:{id}"),
                    name: name.to_owned(),
                    url: format!("steam://rungameid/{id}"),
                    folder,
                    is_ready: state & FULLY_INSTALLED != 0,
                    program: None,
                });
            }
        }
    }
    store
}

fn epic(folder: &Path) -> Store {
    let Ok(items) = records(folder, "", ".item") else { return Store::default() };
    let mut store = Store { games: Vec::new(), is_whole: true };
    for item in items {
        let Some(told) = json(&item) else {
            store.is_whole = false;
            continue;
        };
        let text = |key: &str| told.get(key).and_then(Value::as_str);
        let needed = (|| {
            Some((
                text("CatalogNamespace")?,
                text("CatalogItemId")?,
                text("AppName")?,
                text("DisplayName")?,
                PathBuf::from(text("InstallLocation")?),
            ))
        })();
        let Some((space, catalog, app, name, folder)) = needed else {
            store.is_whole = false;
            continue;
        };
        let kinds: Vec<&str> = told
            .get("AppCategories")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let is_addon = kinds.contains(&"addons") && !kinds.contains(&"addons/launchable");
        let is_of_the_engine = kinds.contains(&"plugins") || kinds.contains(&"plugins/engine");
        let is_away = is_unplugged(&folder);
        if is_addon || is_of_the_engine || !(is_away || folder.is_dir()) {
            continue;
        }
        let triple = format!("{space}:{catalog}:{app}");
        let is_half = told.get("bIsIncompleteInstall").and_then(Value::as_bool).unwrap_or(false);
        store.games.push(Game {
            id: format!("epic:{app}"),
            name: name.to_owned(),
            url: format!(
                "com.epicgames.launcher://apps/{}?action=launch&silent=true",
                utf8_percent_encode(&triple, &WORD)
            ),
            folder,
            is_ready: !(is_away || is_half),
            program: None,
        });
    }
    store
}

struct GogEntry {
    id: String,
    folder: PathBuf,
    name: String,
}

/// What GOG installed, for everybody or for this account.
fn gog_entries(installers: &dyn Installers) -> platform::Result<Vec<GogEntry>> {
    let mut found: Vec<GogEntry> = Vec::new();
    for hive in [Hive::Machine32, Hive::Machine, Hive::User] {
        for key in installers.keys(hive, UNINSTALL)? {
            let id = key.strip_suffix("_is1").filter(|id| id.bytes().all(|byte| byte.is_ascii_digit()));
            let Some(id) = id.filter(|id| !id.is_empty()) else { continue };
            let key = format!(r"{UNINSTALL}\{key}");
            let value = |name: &str| installers.value(hive, &key, name);
            if value("Publisher").as_deref() != Some("GOG.com") || found.iter().any(|entry| entry.id == id) {
                continue;
            }
            let (Some(folder), Some(name)) = (value("InstallLocation"), value("DisplayName")) else {
                return Err(platform::Error::other(format!("{key} says no folder")));
            };
            found.push(GogEntry { id: id.to_owned(), folder: folder.into(), name });
        }
    }
    Ok(found)
}

fn gog(entries: &[GogEntry]) -> Store {
    let mut store = Store { games: Vec::new(), is_whole: true };
    for entry in entries {
        match gog_game(entry) {
            Ok(game) => store.games.extend(game),
            Err(()) => store.is_whole = false,
        }
    }
    store
}

/// `None`: an extension of a game, or a folder that is gone. An error: that cannot be told.
fn gog_game(entry: &GogEntry) -> std::result::Result<Option<Game>, ()> {
    let id = &entry.id;
    let mut game = Game {
        id: format!("gog:{id}"),
        name: entry.name.clone(),
        url: format!("goggalaxy://openGameView/{id}"),
        folder: entry.folder.clone(),
        is_ready: false,
        program: None,
    };
    if is_unplugged(&entry.folder) {
        return Ok(Some(game));
    }
    let record = entry.folder.join(format!("goggame-{id}.info"));
    if !record.try_exists().map_err(drop)? {
        return Ok(None);
    }
    let told = json(&record).ok_or(())?;
    if told.get("rootGameId").and_then(Value::as_str).is_some_and(|root| root != id) {
        return Ok(None);
    }
    let tasks = told.get("playTasks").and_then(Value::as_array).ok_or(())?;
    let is_the_game = |task: &&Value| {
        task.get("isPrimary") == Some(&Value::Bool(true))
            && task.get("type").and_then(Value::as_str) == Some("FileTask")
    };
    let Some(task) = tasks.iter().find(is_the_game) else { return Ok(None) };
    let text = |key: &str| task.get(key).and_then(Value::as_str);
    let inside = |path: &str| entry.folder.join(path.replace('\\', MAIN_SEPARATOR_STR));
    let program = inside(text("path").ok_or(())?);
    // An antivirus takes the program and leaves the game: its file must not go.
    let (Ok(root), Ok(real)) = (entry.folder.canonicalize(), program.canonicalize()) else {
        return Ok(Some(game));
    };
    // The record is a file anybody can write: it starts nothing of another folder.
    if !real.starts_with(&root) {
        return Ok(None);
    }
    game.is_ready = true;
    game.program = Some(Program {
        path: program,
        args: split_words(text("arguments").unwrap_or_default(), false).unwrap_or_default(),
        folder: inside(text("workingDir").unwrap_or_default()),
    });
    Ok(Some(game))
}

fn json(path: &Path) -> Option<Value> {
    let bytes = files::read_shared(path).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(store: &Store) -> Vec<(&str, bool)> {
        store.games.iter().map(|game| (game.id.as_str(), game.is_ready)).collect()
    }

    #[test]
    fn steam_lists_what_is_there_and_says_when_a_drive_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let steam = folder.path().join("Steam");
        let other = folder.path().join("Other");
        let app = |library: &Path, id: &str, state: &str| {
            let text = format!(
                r#""AppState" {{ "appid" "{id}" "name" "Game \"{id}\"" "installdir" "g{id}" "StateFlags" "{state}" }}"#
            );
            put(&library.join(format!("steamapps/appmanifest_{id}.acf")), &text);
            fs::create_dir_all(library.join(format!("steamapps/common/g{id}"))).unwrap();
        };
        app(&steam, "620", "4");
        app(&steam, NO_GAME, "4");
        app(&other, "70", "1026");
        let listed = |third: &str| {
            let text = format!(
                r#""libraryfolders" {{ "0" {{ "path" "{}" }} "1" {{ "path" "{}" }} {third} }}"#,
                steam.display().to_string().replace('\\', r"\\"),
                other.display().to_string().replace('\\', r"\\")
            );
            put(&steam.join("steamapps/libraryfolders.vdf"), &text);
        };
        listed("");
        let store = steam_games(&steam);
        assert_eq!((names(&store), store.is_whole), (vec![("steam:620", true), ("steam:70", false)], true));
        assert_eq!(store.games[0].name, "Game \"620\"");
        assert_eq!(store.games[0].url, "steam://rungameid/620");

        listed(r#""2" { "path" "/no/such/drive" }"#);
        assert!(!steam_games(&steam).is_whole);
        listed("");
        put(&steam.join("steamapps/appmanifest_9.acf"), r#""AppState" { "appid""#);
        let store = steam_games(&steam);
        assert_eq!((store.games.len(), store.is_whole), (2, false), "a manifest being written");
    }

    #[test]
    fn epic_lists_games_and_not_their_extensions() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("Game");
        fs::create_dir_all(&game).unwrap();
        let item = |name: &str, more: Value| {
            let mut told = json!({"AppName": name, "CatalogNamespace": "n", "CatalogItemId": "c d",
                "InstallLocation": game, "DisplayName": name});
            told.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            put(&folder.path().join(format!("m/{name}.item")), &told.to_string());
        };
        item("A", json!({"AppCategories": ["games"]}));
        item("B", json!({"AppCategories": ["addons"]}));
        item("C", json!({"AppCategories": ["plugins/engine"]}));
        item("D", json!({"bIsIncompleteInstall": true}));
        item("E", json!({"InstallLocation": folder.path().join("gone")}));
        item("F", json!({"InstallLocation": r"?:\Games\F"}));
        let store = epic(&folder.path().join("m"));
        assert_eq!(names(&store), [("epic:A", true), ("epic:D", false), ("epic:F", false)]);
        assert!(store.is_whole);
        assert_eq!(
            store.games[0].url,
            "com.epicgames.launcher://apps/n%3Ac%20d%3AA?action=launch&silent=true"
        );
        assert!(!epic(&folder.path().join("none")).is_whole);
    }

    #[test]
    fn gog_starts_a_program_of_the_folder_and_no_other() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("Game");
        put(&root.join("bin/game.exe"), "");
        put(&folder.path().join("evil.exe"), "");
        let ask = |told: Value| {
            put(&root.join("goggame-1.info"), &told.to_string());
            gog(&[GogEntry { id: "1".into(), folder: root.clone(), name: "Game".into() }])
        };
        let task = |path: &str| {
            json!({"playTasks": [{"isPrimary": true, "type": "FileTask", "path": path,
                "arguments": "-a \"b c\"", "workingDir": "bin"}]})
        };
        let store = ask(task(r"bin\game.exe"));
        let program = store.games[0].program.clone().unwrap();
        assert_eq!(program.path, root.join("bin/game.exe"));
        assert_eq!((program.args, program.folder), (vec!["-a".into(), "b c".into()], root.join("bin")));
        assert!(ask(task(r"..\evil.exe")).games.is_empty());
        let mut extension = task(r"bin\game.exe");
        extension["rootGameId"] = json!("2");
        assert!(ask(extension).games.is_empty());
        assert!(!ask(json!({"x": 1})).is_whole);
    }
}
