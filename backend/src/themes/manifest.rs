//! `theme.json`: what a theme says of itself, checked. Spec 01 §3.5; `docs/themes/`.
//!
//! What is needed and wrong leaves the theme out. What is optional and wrong is left out alone, so that a
//! theme loses one sound and not the screen. Each time a line of the log says it.

use std::path::Path;

use platform::files;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::SDK_VERSION;
use crate::foundation::paths::existing_inside;

/// The start-up animation and all the rest. Half a theme over the built-in look was never good.
const SURFACES: [&str; 2] = ["shell", "splash"];
const LONGEST_ID: usize = 64;
/// A sound, a page of the settings.
const LONGEST_NAME: usize = 32;
/// Above it, the home screen would draw every system at once.
const MOST_CELLS: u64 = 16;
/// Longer than any animation worth a wait before the game.
const LONGEST_LAUNCH_MS: u64 = 5000;

/// As the interface reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The SDK it was written for.
    pub api: i64,
    pub author: String,
    pub description: String,
    pub entry: String,
    pub preview: Option<String>,
    pub styles: Option<String>,
    pub provides: Vec<String>,
    /// For the theme itself.
    pub schedule: Option<Value>,
    /// Absent, like the three below: the interface does as without a theme.
    pub home: Option<Value>,
    pub launch: Option<Value>,
    pub sounds: Option<Value>,
    pub settings: Option<Value>,
    pub compatible: bool,
    /// Why it is not, or what was left out.
    pub warnings: Vec<String>,
}

pub fn is_id(text: &str) -> bool {
    is_name(text, LONGEST_ID)
}

fn is_name(text: &str, longest: usize) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    text.len() <= longest
        && text.bytes().next().is_some_and(is_plain)
        && text.bytes().all(|byte| is_plain(byte) || b"_-".contains(&byte))
}

/// Every theme that can be read, by name of folder. A folder that begins with `_` is a model to copy.
pub fn list(themes: &Path) -> Vec<Theme> {
    let entries = std::fs::read_dir(themes).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.retain(|name| !name.starts_with(['.', '_']));
    names.sort();
    names.iter().filter_map(|name| read(&themes.join(name))).collect()
}

/// `None`: no theme there, or one that cannot be loaded.
pub fn read(folder: &Path) -> Option<Theme> {
    let id = folder.file_name()?.to_str()?;
    let file = folder.join("theme.json");
    if !file.is_file() {
        return None;
    }
    let refuse = |why: String| log::warn!("theme {id}: {why}, left out");
    let written = files::read_shared(&file)
        .map_err(|error| error.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|error| error.to_string()));
    match written {
        Ok(written) => check(id, folder, &written).map_err(refuse).ok(),
        Err(error) => {
            refuse(error);
            None
        }
    }
}

fn check(id: &str, folder: &Path, written: &Map<String, Value>) -> Result<Theme, String> {
    let missing: Vec<_> = ["id", "name", "version", "api", "provides"]
        .into_iter()
        .filter(|key| !written.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(format!("{} missing", missing.join(", ")));
    }
    let value = |key: &str| written.get(key).filter(|value| !value.is_null());
    if value("id").and_then(Value::as_str) != Some(id) {
        return Err("its id is not the name of its folder".to_owned());
    }
    let provides = value("provides").and_then(Value::as_array).ok_or("provides is not a list")?;
    let api = match value("api") {
        Some(Value::String(text)) => text.trim().parse().ok(),
        other => other.and_then(Value::as_i64),
    };
    let api = api.ok_or("api is not a whole number")?;

    let file = |key: &str, usual: &str| match written.get(key) {
        None => Some(usual.to_owned()),
        Some(name) => name.as_str().map(str::to_owned),
    };
    let present = |key: &str, usual: &str| file(key, usual).filter(|name| is_file_of(folder, name));
    let entry = present("entry", "index.js").ok_or("its entry is not a file of its folder")?;

    let (known, unknown): (Vec<_>, Vec<_>) =
        provides.iter().map(text).partition(|name| SURFACES.contains(&name.as_str()));
    let absent: Vec<_> = SURFACES.into_iter().filter(|name| !known.iter().any(|it| it == name)).collect();
    let mut warnings = Vec::new();
    if !unknown.is_empty() {
        warnings.push(format!("unknown surface(s) ignored: {}", unknown.join(", ")));
    }
    if !absent.is_empty() {
        warnings.push(format!("incomplete: does not provide {}", absent.join(", ")));
    }
    let words = |key: &str| value(key).map(text).unwrap_or_default();
    let ignore = |what: String| log::warn!("theme {id}: {what}, ignored");
    Ok(Theme {
        id: id.to_owned(),
        name: words("name"),
        version: words("version"),
        api,
        author: words("author"),
        description: words("description"),
        entry,
        preview: present("preview", "preview.png"),
        styles: present("styles", "theme.css"),
        provides: known,
        schedule: value("schedule").cloned(),
        home: value("home").and_then(|home| read_home(home, &ignore)),
        launch: value("launch").and_then(|launch| read_launch(launch, &ignore)),
        sounds: value("sounds").and_then(|sounds| read_sounds(sounds, folder, &ignore)),
        settings: value("settings").and_then(|settings| read_settings(settings, &ignore)),
        compatible: api <= SDK_VERSION && absent.is_empty(),
        warnings,
    })
}

fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// A theme is code somebody downloaded: it names files of its own folder and of no other place. `\` and `:`
/// are refused on both systems, since a theme is written for both.
fn is_file_of(folder: &Path, name: &str) -> bool {
    !name.contains(['\\', ':']) && existing_inside(folder, name).is_some_and(|path| path.is_file())
}

fn read_home(home: &Value, ignore: &dyn Fn(String)) -> Option<Value> {
    let Some(home) = home.as_object() else {
        ignore("home is not an object".to_owned());
        return None;
    };
    let mut kept = Map::new();
    match home.get("paged") {
        // Everything on one page: the interface then counts the columns itself.
        Some(Value::Bool(false)) => drop(kept.insert("paged".to_owned(), false.into())),
        None | Some(Value::Bool(true)) => {}
        Some(other) => ignore(format!("home.paged is {other}")),
    }
    for key in ["cols", "rows"] {
        match home.get(key) {
            Some(number) if number.as_u64().is_some_and(|number| (1..=MOST_CELLS).contains(&number)) => {
                kept.insert(key.to_owned(), number.clone());
            }
            Some(other) => ignore(format!("home.{key} is {other}, not 1 to {MOST_CELLS}")),
            None => {}
        }
    }
    (!kept.is_empty()).then(|| kept.into())
}

/// How long the interface lets the theme play before the game starts.
fn read_launch(launch: &Value, ignore: &dyn Fn(String)) -> Option<Value> {
    match launch.as_object().map(|launch| launch.get("ms")) {
        Some(None) => None,
        Some(Some(ms)) if ms.as_u64().is_some_and(|ms| ms <= LONGEST_LAUNCH_MS) => Some(json!({"ms": ms})),
        _ => {
            ignore(format!("launch is {launch}, not ms from 0 to {LONGEST_LAUNCH_MS}"));
            None
        }
    }
}

fn read_sounds(sounds: &Value, folder: &Path, ignore: &dyn Fn(String)) -> Option<Value> {
    let Some(sounds) = sounds.as_object() else {
        ignore("sounds is not an object".to_owned());
        return None;
    };
    let is_good = |(name, file): &(&String, &Value)| {
        let is_good =
            is_name(name, LONGEST_NAME) && file.as_str().is_some_and(|file| is_file_of(folder, file));
        if !is_good {
            ignore(format!("the sound {name:?} is not a file of its folder: {file}"));
        }
        is_good
    };
    let kept: Map<_, _> =
        sounds.iter().filter(is_good).map(|(name, file)| (name.clone(), file.clone())).collect();
    (!kept.is_empty()).then(|| kept.into())
}

/// The pages the theme's own menu opens. Which ones exist, the interface knows.
fn read_settings(settings: &Value, ignore: &dyn Fn(String)) -> Option<Value> {
    let pages = match settings.as_object().map(|settings| settings.get("pages").unwrap_or(&Value::Null)) {
        Some(Value::Null) => return None,
        Some(Value::Array(pages)) => pages,
        _ => {
            ignore("settings.pages is not a list".to_owned());
            return None;
        }
    };
    let is_page = |page: &&Value| page.as_str().is_some_and(|page| is_name(page, LONGEST_NAME));
    let kept: Vec<_> = pages.iter().filter(is_page).collect();
    if kept.len() < pages.len() {
        ignore(format!("{} of settings.pages are no pages", pages.len() - kept.len()));
    }
    Some(json!({"pages": kept}))
}
