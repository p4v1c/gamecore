//! The files of the consoles that need a permission, and where each one stands.

use std::{
    fs,
    path::{MAIN_SEPARATOR, Path, PathBuf, absolute},
};

use platform::{Os, files};

use super::{Desk, questions::plain, refused};
use crate::{
    App,
    foundation::errors::Result,
    library,
    packs::{self, Tile},
    ports::{
        header::normal,
        permission::{Script, allowed_files, is_allowed, key},
        plan::{name_of, plan, suffix_of},
    },
};

const SHORTCUT: &str = ".lnk";

/// A tile with a folder of games.
pub struct Console {
    pub tile: Tile,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Allowed,
    Changed,
    New,
}

pub struct Entry {
    /// `<console>\<file>`.
    pub name: String,
    pub path: PathBuf,
    pub state: State,
}

pub fn consoles(app: &App, tiles: &[Tile]) -> Result<Vec<Console>> {
    let with_folder = |tile: &Tile| {
        let folder = app.paths.resolve_data_path(tile.roms_path.as_deref()?)?;
        Some(Console { tile: tile.clone(), folder: normal(&folder) })
    };
    let found: Vec<Console> = tiles.iter().filter(|tile| !tile.is_app()).filter_map(with_folder).collect();
    for console in &found {
        if let Some(pack) = library::pack_of(app, &console.tile) {
            packs::sync_library(app, &pack, &console.folder);
        }
    }
    if found.is_empty() {
        let file = app.paths.config_file("systems.json");
        let file = file.display();
        return Err(refused(format!("no console in {file}: is the drive of the games plugged in?")));
    }
    Ok(found)
}

pub fn is_shortcut(path: &Path) -> bool {
    suffix_of(path) == SHORTCUT
}

fn is_same_place(a: &Path, b: &Path) -> bool {
    files::path_identity(a) == files::path_identity(b)
}

impl Desk<'_> {
    pub fn is_on_windows(&self) -> bool {
        self.app.machine.capabilities.system == Os::Windows
    }

    pub fn console(&self, name: &str) -> Result<&Console> {
        let found = self.consoles.iter().find(|console| console.tile.id.as_str().eq_ignore_ascii_case(name));
        found.ok_or_else(|| {
            let mut ids: Vec<&str> = self.consoles.iter().map(|console| console.tile.id.as_str()).collect();
            ids.sort_unstable();
            refused(format!("there is no console “{name}” here. Yours are: {}", ids.join(", ")))
        })
    }

    pub fn console_of(&self, path: &Path) -> Option<&Console> {
        self.consoles
            .iter()
            .find(|console| path.parent().is_some_and(|it| is_same_place(it, &console.folder)))
    }

    fn may_need_permission(&self, path: &Path) -> bool {
        let ports = &self.app.machine.ports;
        suffix_of(path) == ports.suffix() || ports.needs_permission(path)
    }

    /// Every file that needs a permission.
    ///
    /// Not MAME's own `.cmd` files, which nothing runs, nor a shortcut on a console that lists none: allowed or
    /// not, it would never show up.
    pub fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for console in &self.consoles {
            let found = fs::read_dir(&console.folder).into_iter().flatten().flatten();
            let mut paths: Vec<PathBuf> =
                found.map(|entry| entry.path()).filter(|path| self.may_need_permission(path)).collect();
            paths.sort();
            for path in paths.into_iter().filter(|path| path.is_file()) {
                if let Some(state) = self.state(console, &path) {
                    let name = format!("{}{MAIN_SEPARATOR}{}", console.tile.id, name_of(&path));
                    entries.push(Entry { name, path, state });
                }
            }
        }
        entries
    }

    fn state(&self, console: &Console, path: &Path) -> Option<State> {
        if self.is_allowed(path) {
            return Some(State::Allowed);
        }
        if allowed_files(&self.app.paths).contains_key(&key(path)) {
            return Some(State::Changed);
        }
        let mut patterns = console.tile.extensions.iter().flatten();
        let would_show = !is_shortcut(path) || patterns.any(|pattern| pattern.eq_ignore_ascii_case("*.lnk"));
        (would_show && plan(self.app, &console.tile, path).is_err()).then_some(State::New)
    }

    pub fn is_allowed(&self, path: &Path) -> bool {
        Script::open(path).is_ok_and(|script| is_allowed(self.app, path, &script))
    }

    /// The file `list` calls `<console>\<file>`, or the one at this path.
    pub fn find(&self, name: &str) -> Result<PathBuf> {
        let parts = name.split_once(['/', '\\']);
        let of_list = parts.and_then(|(id, file)| Some(self.console(id).ok()?.folder.join(file)));
        let path = normal(&of_list.map_or_else(|| absolute(name), Ok)?);
        if self.console_of(&path).is_none() {
            return Err(refused(format!(
                "{name} is not in the folder of a console. Put it in {}, then run gamecore-port.",
                self.folder_of_a_console()
            )));
        }
        if !path.is_file() {
            return Err(refused(format!("there is no file {}", path.display())));
        }
        if !self.may_need_permission(&path) {
            let kinds = if self.is_on_windows() { "a .cmd or a .lnk file" } else { "a .sh file" };
            return Err(refused(format!("{} needs no permission: only {kinds} does", name_of(&path))));
        }
        Ok(path)
    }

    pub fn folder_of_a_console(&self) -> String {
        self.app.paths.roms().join("<console>").display().to_string()
    }

    pub fn list(&mut self) -> Result<()> {
        let entries = self.entries();
        let present: Vec<String> = entries.iter().map(|entry| key(&entry.path)).collect();
        let word = |state| match state {
            State::Allowed => "allowed",
            State::Changed => "changed",
            State::New => "new",
        };
        let mut rows: Vec<(&str, String)> =
            entries.iter().map(|entry| (word(entry.state), entry.name.clone())).collect();
        let gone = allowed_files(&self.app.paths).into_iter().map(|(key, _)| key);
        let gone = gone.filter(|key| !present.contains(key));
        rows.extend(gone.map(|key| ("gone", key.replace('/', std::path::MAIN_SEPARATOR_STR))));
        if rows.is_empty() {
            self.say("  No game yet.")?;
        }
        for (state, name) in &rows {
            self.say(format!("  {state:<8} {}", plain(name)))?;
        }
        if entries.iter().any(|entry| entry.state != State::Allowed) {
            self.say(
                "\nA new or a changed file stays out of the library until you run gamecore-port and allow it.",
            )?;
        }
        if self.recipes.is_empty() {
            return Ok(());
        }
        self.say(
            "\nGames that `gamecore-port add <game>` downloads. You bring your own copy of the original:",
        )?;
        let names: Vec<String> = self
            .recipes
            .iter()
            .map(|(id, recipe)| format!("  {id:<11} {}, by {}", recipe.name, recipe.project))
            .collect();
        self.say(names.join("\n"))
    }
}
