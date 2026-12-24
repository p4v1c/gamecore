//! `gamecore split-systems`: the games of a tile that became several move to their own. Spec 02 §1.11.
//!
//! Typed by a person, never called by GameCore: a PC that does not run it keeps its old tiles, and they
//! still start. It only prints until `--apply`, which renames and never copies, deletes or writes over.

mod apply;
mod console;
mod open;
mod plan;
mod tiles;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use platform::{files, roots::Roots};
use serde_json::Value;

use self::plan::{Packs, Split};
use crate::{
    App,
    foundation::{Error, PackId, config::Config, database::Database, errors::Result, paths::Paths},
    packs,
};

const GRID: &str = "systems.json";
/// There only while the grid is being written.
const GRID_BEFORE: &str = "systems.before-split.json";
const USAGE: &str = "usage: gamecore split-systems [--data <folder>] [--apply]";

pub fn command(args: &[String]) -> ExitCode {
    let mut roots = Roots::find();
    let mut is_apply = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.as_slice().first()) {
            ("--apply", _) => is_apply = true,
            ("--data", Some(folder)) => {
                roots.data = PathBuf::from(folder);
                args.next();
            }
            _ => return refuse(2, USAGE),
        }
    }
    // Relative, the paths printed would mean nothing.
    roots.data = std::path::absolute(&roots.data).unwrap_or(roots.data);
    if open::is_root() {
        return refuse(2, "run it as the player, not as root: the folders it makes would be root's");
    }
    if !roots.data.join("config/systems.json").is_file() {
        return refuse(2, &format!("no config/systems.json under {}", roots.data.display()));
    }
    let config = Config::read(&roots.root);
    let app = App::new(roots, config, platform::real());
    match run(&app, is_apply) {
        Ok(lines) => {
            println!("{}", lines.join("\n"));
            ExitCode::SUCCESS
        }
        Err(error) => refuse(1, &error.words()),
    }
}

fn refuse(code: u8, why: &str) -> ExitCode {
    eprintln!("split-systems: {why}");
    ExitCode::from(code)
}

fn run(app: &App, is_apply: bool) -> Result<Vec<String>> {
    let listed = packs::every_pack(app)?;
    let removed = listed.iter().filter(|it| it.is_removed).map(|it| it.pack.id.to_string()).collect();
    let packs: Packs = listed.into_iter().map(|it| (it.pack.id.clone(), it.pack)).collect();
    let grid = read_grid(&app.paths, &packs)?;
    let mut splits = plan::plan(&app.paths, &packs, &grid)?;
    if splits.is_empty() {
        return Ok(vec!["Nothing to split: no tile of the grid became several.".to_owned()]);
    }
    if !is_apply {
        return describe(&app.paths, &packs, &removed, &grid, &splits);
    }
    let open = open::emulators(app, &splits, &packs)?;
    if !open.is_empty() {
        return Err(Error::conflict(format!(
            "an emulator is running, or its program cannot be checked. Close the game first:\n  {}",
            open.join("\n  ")
        )));
    }
    let add = |ids: &[PackId]| packs::add_tiles(app, ids);
    let mut said = carry_out(&app.paths, &app.db, &packs, &removed, &grid, &mut splits, &add)?;
    said.push("\nDone. Start GameCore again: it reads its grid anew.".to_owned());
    Ok(said)
}

/// The grid, with the tiles that a run cut between two of its writes had taken off.
fn read_grid(paths: &Paths, packs: &Packs) -> Result<Vec<Value>> {
    let grid = read_rows(&paths.config_file(GRID))?;
    let before = paths.config_file(GRID_BEFORE);
    if !before.try_exists()? {
        return Ok(grid);
    }
    Ok(tiles::with_taken_off(read_rows(&before)?, grid, packs))
}

fn read_rows(path: &Path) -> Result<Vec<Value>> {
    let bytes = files::read_shared(path)?;
    let name = path.file_name().unwrap_or_default().display();
    serde_json::from_slice(&bytes).map_err(|error| Error::invalid(format!("{name} is damaged: {error}")))
}

/// The grid last: cut short, the next run still finds the old tile, or the copy that names it, and goes on.
/// `add` puts tiles on the grid.
fn carry_out(
    paths: &Paths,
    database: &Database,
    packs: &Packs,
    removed: &BTreeSet<String>,
    grid: &[Value],
    splits: &mut [Split],
    add: &dyn Fn(&[PackId]) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let mut said = Vec::new();
    for split in splits.iter_mut() {
        said.extend(apply::move_files(split));
        said.extend(apply::move_hours(database, split)?);
    }
    said.extend(apply::edit_settings(paths, splits, packs, true)?);

    let file = paths.config_file(GRID);
    let write = |rows: Vec<Value>| apply::write_json(&file, &Value::Array(rows));
    let new = tiles::missing(grid, splits, packs, removed);
    // `packs` adds no tile whose games an old one still holds: the old ones leave first, and are written
    // beside the grid until the last write.
    let before = paths.config_file(GRID_BEFORE);
    apply::write_json(&before, &grid.into())?;
    write(tiles::without_old(grid, splits))?;
    let added = add(&new).and_then(|_| read_rows(&file));
    match added {
        Ok(full) => write(tiles::in_place(grid, full, splits, &new))?,
        Err(error) => {
            write(grid.to_vec())?;
            fs::remove_file(&before)?;
            return Err(error);
        }
    }
    fs::remove_file(&before)?;
    said.extend(tiles::notes(splits, &new));
    Ok(said)
}

fn describe(
    paths: &Paths,
    packs: &Packs,
    removed: &BTreeSet<String>,
    grid: &[Value],
    splits: &[Split],
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for split in splits {
        let new: Vec<&str> = split.new.iter().map(|id| id.as_str()).collect();
        lines.push(format!("\n== {} -> {}", split.old, new.join(", ")));
        for step in &split.moves {
            lines.push(format!("  move {:<9} {}", step.what, step.from.display()));
            lines.push(format!("       {:<9} -> {}", "", step.to.display()));
        }
        lines.extend(split.hours.iter().map(|(name, system)| format!("  playtime  {name} -> {system}")));
        lines.extend(split.kept.iter().map(|it| format!("  keep      {}  ({})", it.path.display(), it.why)));
    }
    let notes = apply::edit_settings(paths, splits, packs, false)?;
    let more = tiles::notes(splits, &tiles::missing(grid, splits, packs, removed));
    lines.extend(notes.iter().chain(&more).map(|note| format!("  {note}")));
    let count = |what| splits.iter().flat_map(|split| &split.moves).filter(|step| step.what == what).count();
    lines.push(format!("\n{} game(s) and {} .sav file(s) to move.", count("rom"), count("save")));
    lines.push("Dry run: nothing was changed. Back up, close every game, then add --apply.".to_owned());
    Ok(lines)
}

#[cfg(test)]
mod tests;
