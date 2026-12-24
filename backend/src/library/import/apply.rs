//! Copies what the plan says, then makes the settings speak of this PC.

use std::{fs, io, path::Path};

use platform::{Disks, files};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use super::{
    ASIDE, DATABASE, Order,
    plan::{self, FileCopy, Plan},
};
use crate::foundation::errors::Result;

const OTHER_LINUX_PLACES: [&str; 8] =
    ["/home/", "/opt/", "/usr/", "/var/", "/etc/", "/run/", "/mnt/", "/media/"];

/// Gives what the player should know. One file that fails costs that file.
pub fn copy_all(order: &Order, plan: &Plan, disks: &dyn Disks) -> Result<Vec<String>> {
    let dest = &order.dest;
    let mut notes = Vec::new();
    for copy in &plan.copies {
        let target = dest.join(&copy.to);
        let folder = target.parent().unwrap_or(dest);
        let copied = fs::create_dir_all(files::long_path(folder)).and_then(|()| {
            if is_settings(&copy.to) {
                return copy_settings(order, copy, disks, &mut notes);
            }
            disks.copy_file(&copy.source, &target)
        });
        if let Err(error) = copied {
            notes.push(format!("{}: NOT copied: {error}", copy.from));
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

/// A file whose paths may lead into the folder of Linux. `name`: where it goes.
pub fn is_settings(name: &str) -> bool {
    name.starts_with("config/") && name.ends_with(".json")
}

/// The original first, then the file with its new paths, whole under its name: cut anywhere, the next run
/// goes on, and no file is left that speaks of Linux.
fn copy_settings(
    order: &Order,
    copy: &FileCopy,
    disks: &dyn Disks,
    notes: &mut Vec<String>,
) -> io::Result<()> {
    let (name, target) = (&copy.to, order.dest.join(&copy.to));
    let moved = with_new_paths(order, &copy.source)?;
    notes.extend(moved.elsewhere.iter().map(|path| format!("{name}: Linux path left as it is: {path}")));
    let Some(bytes) = moved.bytes else { return disks.copy_file(&copy.source, &target) };
    let original = order.dest.join(ASIDE).join(name);
    if !plan::is_same(&copy.source, &original) {
        fs::create_dir_all(files::long_path(original.parent().unwrap_or(&order.dest)))?;
        disks.copy_file(&copy.source, &original)?;
    }
    files::write_atomically(&files::long_path(&target), &bytes)?;
    let (from, to) = (&order.linux_root, order.dest.display());
    notes.push(format!("{name}: paths under {from} now lead into {to} (original in {ASIDE})"));
    Ok(())
}

#[derive(Default)]
pub struct Moved {
    /// `None`: no path of the file changes.
    pub bytes: Option<Vec<u8>>,
    elsewhere: Vec<String>,
}

pub fn with_new_paths(order: &Order, settings: &Path) -> io::Result<Moved> {
    let bytes = files::read_shared(&files::long_path(settings))?;
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    // Damaged on Linux already: whoever reads it says so.
    let Ok(before) = serde_json::from_slice::<Value>(text) else { return Ok(Moved::default()) };
    let mut after = before.clone();
    let mut elsewhere = Vec::new();
    rewrite(&mut after, order, &mut elsewhere);
    let bytes = if after == before { None } else { Some(serde_json::to_vec_pretty(&after)?) };
    Ok(Moved { bytes, elsewhere })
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
