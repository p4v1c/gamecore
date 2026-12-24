//! Copies what the plan says, then makes the settings speak of this PC.

use std::{fs, path::Path};

use platform::{Disks, files};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use super::{ASIDE, Order, plan::Plan};
use crate::foundation::errors::Result;

const OTHER_LINUX_PLACES: [&str; 8] =
    ["/home/", "/opt/", "/usr/", "/var/", "/etc/", "/run/", "/mnt/", "/media/"];
const DATABASE: &str = "config/playtime.db";

/// Gives what the player should know. One file that fails costs that file.
pub fn copy_all(order: &Order, plan: &Plan, disks: &dyn Disks) -> Result<Vec<String>> {
    let dest = &order.dest;
    let mut notes = Vec::new();
    for copy in &plan.copies {
        let target = dest.join(&copy.to);
        let folder = target.parent().unwrap_or(dest);
        let copied = fs::create_dir_all(files::long_path(folder))
            .and_then(|()| disks.copy_file(&copy.source, &target));
        if let Err(error) = copied {
            notes.push(format!("{}: NOT copied: {error}", copy.from));
        } else if copy.to.starts_with("config/") && copy.to.ends_with(".json") {
            notes.extend(move_paths(order, &copy.to)?);
        }
    }
    let database = dest.join(DATABASE);
    if database.is_file() {
        let verdict = verdict(&database).unwrap_or_else(|error| error.to_string());
        notes.push(format!("{DATABASE}: integrity check {verdict}"));
    }
    Ok(notes)
}

fn verdict(database: &Path) -> rusqlite::Result<String> {
    Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?.query_row(
        "PRAGMA integrity_check",
        [],
        |row| row.get(0),
    )
}

/// Rewrites the paths of one settings file. The original stays aside.
fn move_paths(order: &Order, name: &str) -> Result<Vec<String>> {
    let target = order.dest.join(name);
    let bytes = files::read_shared(&files::long_path(&target))?;
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    // Damaged on Linux already: whoever reads it says so.
    let Ok(before) = serde_json::from_slice::<Value>(text) else { return Ok(Vec::new()) };
    let mut after = before.clone();
    let mut elsewhere = Vec::new();
    rewrite(&mut after, order, &mut elsewhere);
    let mut notes: Vec<String> =
        elsewhere.iter().map(|path| format!("{name}: Linux path left as it is: {path}")).collect();
    if after == before {
        return Ok(notes);
    }
    let original = order.dest.join(ASIDE).join(name);
    if original.symlink_metadata().is_err() {
        fs::create_dir_all(files::long_path(original.parent().unwrap_or(&order.dest)))?;
        files::write_atomically(&files::long_path(&original), &bytes)?;
    }
    files::write_atomically(&files::long_path(&target), &serde_json::to_vec_pretty(&after)?)?;
    let (from, to) = (&order.linux_root, order.dest.display());
    notes.push(format!("{name}: paths under {from} now lead into {to} (original in {ASIDE})"));
    Ok(notes)
}

fn rewrite(value: &mut Value, order: &Order, elsewhere: &mut Vec<String>) {
    match value {
        Value::Object(fields) => fields.values_mut().for_each(|value| rewrite(value, order, elsewhere)),
        Value::Array(values) => values.iter_mut().for_each(|value| rewrite(value, order, elsewhere)),
        Value::String(path) => {
            let inside = path.strip_prefix(order.linux_root.trim_end_matches('/'));
            if let Some(inside) = inside.and_then(|rest| rest.strip_prefix('/')) {
                let parts = inside.split('/').filter(|part| !part.is_empty());
                *path = parts.fold(order.dest.clone(), |path, part| path.join(part)).to_string_lossy().into();
            } else if OTHER_LINUX_PLACES.iter().any(|place| path.starts_with(place)) {
                elsewhere.push(path.clone());
            }
        }
        _ => {}
    }
}
