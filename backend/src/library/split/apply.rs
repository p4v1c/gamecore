//! Carries a plan out. Every change of a file is a rename on one disk: nothing is copied, deleted or
//! written over, and a second run finds what the first one left.

use std::{fs, io};

use platform::files;
use rusqlite::{Transaction, params};
use serde_json::{Map, Value, json};

use super::plan::{Kept, Move, Packs, Split};
use crate::{
    foundation::{PackId, database::Database, errors::Result, paths::Paths},
    library::ids::names,
};

/// Gives one line for each thing done or left.
pub fn move_files(split: &mut Split) -> Vec<String> {
    let mut said = Vec::new();
    let mut waiting = Vec::new();
    for step in std::mem::take(&mut split.moves) {
        let is_game = step.what == "rom";
        waiting.push(step);
        if is_game {
            move_game(&std::mem::take(&mut waiting), split, &mut said);
        }
    }
    // Of no game: the frames of a console.
    for step in &waiting {
        said.push(account(step, rename(step).err().as_ref()));
    }
    said
}

/// A game and what is filed under it, the game last: cut short, the next run still finds it in the old folder
/// and goes on. Its save goes with it or stays with it.
fn move_game(steps: &[Move], split: &mut Split, said: &mut Vec<String>) {
    let mut moved = Vec::new();
    let mut lines = Vec::new();
    for step in steps {
        let error = match rename(step) {
            Ok(()) => {
                moved.push(step);
                None
            }
            Err(error) if ["rom", "save", "companion"].contains(&step.what) => {
                let why = format!("{} cannot be moved: {error}", step.from.display());
                said.extend(moved.into_iter().filter_map(put_back));
                return keep_game(steps, &why, split, said);
            }
            Err(error) => Some(error),
        };
        lines.push(account(step, error.as_ref()));
    }
    said.extend(lines);
}

fn account(Move { from, to, what }: &Move, error: Option<&io::Error>) -> String {
    match error {
        None => format!("MOVED {what} {} -> {}", from.display(), to.display()),
        Some(error) => format!("KEPT {what} {}: {error}", from.display()),
    }
}

/// Gives a line when it could not be done.
fn put_back(step: &Move) -> Option<String> {
    let back = Move { from: step.to.clone(), to: step.from.clone(), what: step.what };
    let error = rename(&back).err()?;
    Some(format!("LEFT {} {}, whose game stays in the old folder: {error}", step.what, step.to.display()))
}

fn keep_game(steps: &[Move], why: &str, split: &mut Split, said: &mut Vec<String>) {
    said.extend(steps.iter().map(|step| format!("KEPT {} {}: {why}", step.what, step.from.display())));
    let Some(game) = steps.last() else { return };
    let name = game.from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    split.games.remove(&name);
    split.hours.retain(|(key, _)| *key != name);
    split.kept.push(Kept { path: game.from.clone(), why: why.to_owned(), is_game: true });
}

fn rename(step: &Move) -> io::Result<()> {
    if step.to.symlink_metadata().is_ok() {
        return Err(io::Error::other("the destination exists"));
    }
    if let Some(folder) = step.to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::rename(&step.from, &step.to)
}

/// The rows of every profile. One already there wins, and the old one stays.
pub fn move_hours(database: &Database, split: &Split) -> Result<Vec<String>> {
    if split.hours.is_empty() {
        return Ok(Vec::new());
    }
    database.run(|connection| {
        let change = connection.transaction()?;
        let mut said = Vec::new();
        let has_sessions = change.table_exists(None, "sessions")?;
        for (key, system) in &split.hours {
            let is_settings = *key == format!("{}:settings", split.old);
            let new_key = if is_settings { format!("{system}:settings") } else { key.clone() };
            let row = Row { old: &split.old, key, new: system, new_key: &new_key };
            let (total, profiles) =
                (row.rename(&change, "playtime")?, row.rename(&change, "profile_playtime")?);
            if total.moved + profiles.moved > 0 {
                if has_sessions {
                    row.rename(&change, "sessions")?;
                }
                said.push(format!("MOVED playtime {}/{key} -> {system}/{new_key}", split.old));
            }
            let left = total.left + profiles.left;
            if left > 0 {
                said.push(format!(
                    "KEPT playtime {}/{key}: {left} row(s), {system} already has them",
                    split.old
                ));
            }
        }
        change.commit()?;
        Ok(said)
    })
}

struct Row<'a> {
    old: &'a PackId,
    key: &'a str,
    new: &'a PackId,
    new_key: &'a str,
}

struct Renamed {
    moved: usize,
    /// The rows that could not follow.
    left: usize,
}

impl Row<'_> {
    fn rename(&self, change: &Transaction<'_>, table: &str) -> rusqlite::Result<Renamed> {
        let (old, new) = (self.old.as_str(), self.new.as_str());
        let moved = change.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET system_id = ?1, game_key = ?2 WHERE system_id = ?3 AND game_key = ?4"
            ),
            params![new, self.new_key, old, self.key],
        )?;
        let count = format!("SELECT count(*) FROM {table} WHERE system_id = ?1 AND game_key = ?2");
        let left: i64 = change.query_row(&count, params![old, self.key], |row| row.get(0))?;
        Ok(Renamed { moved, left: left as usize })
    }
}

/// The settings that name a system. `write`: `false` for a plan, which only says what would change.
pub fn edit_settings(paths: &Paths, splits: &[Split], packs: &Packs, write: bool) -> Result<Vec<String>> {
    let mut said = Vec::new();
    type Edit = fn(&mut Map<String, Value>, &Split, &Packs, &mut Vec<String>);
    let files: [(&str, bool, Edit); 4] = [
        ("controller-autoconfig.json", false, edit_pads),
        ("bezel-choices.json", true, edit_bezel_choices),
        ("bezel-corrections.json", true, edit_bezel_corrections),
        ("overlays.json", false, edit_overlays),
    ];
    for (name, is_sorted, edit) in files {
        let path = paths.config_file(name);
        // Missing or damaged: there is nothing to rename in it, and nothing is written over it.
        let Ok(bytes) = files::read_shared(&path) else { continue };
        let Ok(Value::Object(before)) = serde_json::from_slice(&bytes) else {
            said.push(format!("{name}: not readable, left as it is"));
            continue;
        };
        let mut after = before.clone();
        for split in splits {
            edit(&mut after, split, packs, &mut said);
        }
        if write && after != before {
            let mut after = Value::Object(after);
            if is_sorted {
                after.sort_all_objects();
            }
            write_json(&path, &after)?;
        }
    }
    Ok(said)
}

pub fn write_json(path: &std::path::Path, value: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(files::write_atomically(path, &bytes)?)
}

fn object<'a>(map: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
    map.get_mut(key).and_then(Value::as_object_mut)
}

/// Whether pads are set up for the emulator: a choice of the pack that owns it.
fn edit_pads(settings: &mut Map<String, Value>, split: &Split, _: &Packs, said: &mut Vec<String>) {
    let Some(switches) = object(settings, "packs") else { return };
    if switches.contains_key(split.owner.as_str()) {
        return;
    }
    if let Some(choice) = switches.shift_remove(split.old.as_str()) {
        switches.insert(split.owner.to_string(), choice);
        said.push(format!("controller-autoconfig.json: {} -> {}", split.old, split.owner));
    }
}

fn edit_bezel_choices(choices: &mut Map<String, Value>, split: &Split, _: &Packs, said: &mut Vec<String>) {
    let old = split.old.as_str();
    for (name, system) in &split.games {
        let Some(key) = names::identity(name) else { continue };
        let system = system.as_str();
        if choices.get(system).is_some_and(|chosen| chosen.get(&key).is_some()) {
            continue;
        }
        let Some(picked) = object(choices, old).and_then(|mine| mine.shift_remove(&key)) else { continue };
        if picked.as_str().is_some_and(|picked| picked.starts_with(&format!("{old}."))) {
            // The frame of the old system, which the new one cannot offer.
            said.push(format!("bezel-choices.json: {old}/{key} dropped, {picked} is no bezel of {system}"));
            continue;
        }
        if let Some(chosen) = choices.entry(system).or_insert_with(|| json!({})).as_object_mut() {
            chosen.insert(key.clone(), picked);
            said.push(format!("bezel-choices.json: {old}/{key} -> {system}"));
        }
    }
    if choices.get(old).and_then(Value::as_object).is_some_and(Map::is_empty) {
        choices.shift_remove(old);
    }
}

/// `mgba/gba@3:2` becomes `gba@3:2`.
fn edit_bezel_corrections(all: &mut Map<String, Value>, split: &Split, _: &Packs, said: &mut Vec<String>) {
    let start = format!("{}/", split.old);
    let keys: Vec<String> = all.keys().filter(|key| key.starts_with(&start)).cloned().collect();
    for key in keys {
        let Some(new_key) = key.strip_prefix(&start) else { continue };
        let console = new_key.split('@').next().unwrap_or_default();
        let is_new = split.new.iter().any(|id| id.as_str() == console);
        if is_new
            && !all.contains_key(new_key)
            && let Some(correction) = all.shift_remove(&key)
        {
            all.insert(new_key.to_owned(), correction);
            said.push(format!("bezel-corrections.json: {key} -> {new_key}"));
        }
    }
}

fn edit_overlays(overlays: &mut Map<String, Value>, split: &Split, packs: &Packs, said: &mut Vec<String>) {
    let Some(Value::Object(old)) = overlays.get(split.old.as_str()).cloned() else { return };
    for id in &split.new {
        let pack = packs.get(id);
        let asset = pack.and_then(|pack| pack.overlay.as_ref()).and_then(|overlay| overlay.asset.as_ref());
        let (Some(pack), Some(asset)) = (pack, asset) else { continue };
        if !overlays.contains_key(id.as_str()) {
            // Its `hole` is the old one: `bezels` measures the picture itself when it is there.
            let mut entry = old.clone();
            entry.insert("label".to_owned(), json!(pack.label));
            entry.insert("overlay_asset".to_owned(), json!(format!("assets/overlays/{asset}")));
            overlays.insert(id.to_string(), Value::Object(entry));
            said.push(format!("overlays.json: {id} added from {}", split.old));
        }
    }
}
