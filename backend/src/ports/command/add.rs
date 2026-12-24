//! Putting a game in the library: its script, and the permission of that script.

use std::{
    fs,
    path::{Component, Path, PathBuf, absolute},
    process::Command,
};

use platform::{PortProgram, files};

use super::{Desk, arguments::NewGame, questions::plain, recipes::Recipe, refused};
use crate::{
    foundation::{errors::Result, text},
    ports::{
        header::normal,
        permission::Script,
        plan::{header, name_of},
    },
};

/// Where a new script goes, and what it says.
struct NewScript {
    path: PathBuf,
    text: String,
    label: String,
}

impl NewScript {
    /// What is there may be the owner's own version, or have come over the network.
    fn refuse_another(&self) -> Result<()> {
        let is_there = fs::symlink_metadata(&self.path).is_ok();
        if is_there && !fs::read(&self.path).is_ok_and(|there| there == self.text.as_bytes()) {
            return Err(refused(format!(
                "{} is already there, and it is another script. Delete it first, or choose another name with \
                 --name.",
                self.path.display()
            )));
        }
        Ok(())
    }
}

impl Desk<'_> {
    pub fn add(&mut self, game: &NewGame) -> Result<()> {
        let id = game.game.to_lowercase();
        let recipe = self.recipes.iter().find(|(known, _)| *known == id).map(|(_, recipe)| recipe.clone());
        if let Some(recipe) = recipe {
            if !game.args.is_empty() || !game.saves.is_empty() {
                return Err(refused(format!(
                    "{} comes with its settings: --args and --saves are for a game of this PC",
                    game.game
                )));
            }
            return self.add_recipe(game, &id, &recipe);
        }
        match &game.console {
            Some(console) => self.add_program(console, game),
            None => Err(refused(format!(
                "GameCore cannot download “{0}” (gamecore-port list). For a game of this PC, say its console \
                 first: gamecore-port add <console> \"{0}\"",
                game.game
            ))),
        }
    }

    fn add_program(&mut self, console: &str, game: &NewGame) -> Result<()> {
        self.console(console)?;
        let (program, own_name) = self.program(&game.game)?;
        let folder = program.parent().unwrap_or(Path::new(""));
        let entry = name_of(&program);
        let name = game.name.as_ref().unwrap_or(&own_name);
        let script = self.reserve(console, name, folder, &entry, &game.args, &game.saves)?;
        self.publish(&script)?;
        self.say(format!(
            "{} is in the library, under {}.",
            plain(text::stem(&name_of(&script.path))),
            script.label
        ))?;
        for save in header(self.app, &script.path, &Script::open(&script.path)?).saves() {
            if !save.is_dir() {
                self.say(format!(
                    "{} is not there yet. Start the game once, or check the name: until then a second profile \
                     cannot play it.",
                    plain(&save.to_string_lossy())
                ))?;
            }
        }
        Ok(())
    }

    fn add_recipe(&mut self, game: &NewGame, id: &str, recipe: &Recipe) -> Result<()> {
        let console = game.console.as_ref().unwrap_or(&recipe.system);
        let name = game.name.as_ref().unwrap_or(&recipe.name);
        let folder = self.app.paths.ports().join(id);
        // Before the download, which is long.
        let script = self.reserve(console, name, &folder, &recipe.entry, &recipe.args, &recipe.saves)?;
        self.say(format!(
            "{}, by {} {}.\nYou need {}\n",
            recipe.name, recipe.project, recipe.version, recipe.bring
        ))?;
        self.fetch(id, recipe, &folder)?;
        self.publish(&script)?;
        self.say(format!(
            "\n{} is in the library, under {}.\nThe game's folder: {}",
            text::stem(&name_of(&script.path)),
            script.label,
            folder.display()
        ))?;
        if self.ask("Start it now? The first start may need a mouse and a keyboard.")? {
            // Not the script: it is where the network writes, and nothing holds it while we ask.
            let args = shlex::split(&recipe.args).unwrap_or_default();
            Command::new(folder.join(&recipe.entry)).args(args).current_dir(&folder).spawn()?;
        }
        Ok(())
    }

    /// The program and the game's name, for a folder or a program of this PC.
    fn program(&self, what: &str) -> Result<(PathBuf, String)> {
        let ports = &self.app.machine.ports;
        let (one, a_program) =
            if self.is_on_windows() { (".exe", "an .exe") } else { ("program", "a program") };
        let mut path = normal(&absolute(what)?);
        let mut name = name_of(&path);
        if path.is_dir() {
            let entries = fs::read_dir(&path)?.flatten().map(|entry| entry.path());
            let mut found: Vec<PathBuf> = entries.filter(|file| ports.is_program(file)).collect();
            found.sort();
            path = match found.as_slice() {
                [] => return Err(refused(format!("there is no {one} in {}", path.display()))),
                [only] => only.clone(),
                several => {
                    let names: Vec<String> = several.iter().map(|file| name_of(file)).collect();
                    return Err(refused(format!(
                        "{} has several programs. Give the right one: {}",
                        path.display(),
                        names.join(", ")
                    )));
                }
            };
        } else {
            name = text::stem(&name).to_owned();
        }
        if !ports.is_program(&path) {
            return Err(refused(format!(
                "{what} is not a game GameCore can download (gamecore-port list), nor a folder or {a_program} of \
                 this PC"
            )));
        }
        // Once every link is followed.
        let real = path.canonicalize()?;
        let holds_it = |folder: &Path| folder.canonicalize().is_ok_and(|folder| real.starts_with(folder));
        if self.consoles.iter().any(|console| holds_it(&console.folder)) {
            return Err(refused(format!(
                "move the game out of the folder of a console: files sent over the network land there, and one \
                 could replace it. {} is a good place.",
                self.app.paths.ports().display()
            )));
        }
        Ok((path, name))
    }

    /// Never over a file that says something else.
    fn reserve(
        &self,
        console: &str,
        name: &str,
        folder: &Path,
        entry: &str,
        args: &str,
        saves: &[String],
    ) -> Result<NewScript> {
        let ports = &self.app.machine.ports;
        let console = self.console(console)?;
        let is_name = text::base_name(name) == name
            && !name.starts_with('.')
            && self.app.machine.programs.safe_file_name(name) == name
            && ports.name_fault(name).is_none();
        if name.is_empty() || !is_name {
            return Err(refused(format!("“{name}” cannot be the name of a file. Choose one with --name.")));
        }
        let path = console.folder.join(format!("{name}{}", ports.suffix()));

        // Relative, so the player's folder can move to another disk.
        let data = &self.app.paths.roots().data;
        let is_ours = is_inside(folder, data) && is_inside(&console.folder, data);
        let seen = if is_ours { relative(folder, &console.folder) } else { folder.to_owned() };
        let home = &self.app.paths.roots().home;
        let saves: Vec<String> = saves
            .iter()
            // It would be the whole folder of the game, and another profile's launch puts a link in its place.
            .filter(|save| !save.trim().is_empty())
            .map(|save| {
                let is_of_script = path.with_file_name(save) == ports.expand(save, &path, home);
                let is_of_game = is_of_script && !Path::new(save).is_absolute();
                if is_of_game { seen.join(save).to_string_lossy().into_owned() } else { save.clone() }
            })
            .collect();
        let text = ports.script(&PortProgram { folder: &seen, entry, args, saves: &saves });
        let mut words = [name, entry, args].into_iter().chain(saves.iter().map(String::as_str));
        if words.any(|word| word.contains(char::is_control))
            || seen.to_string_lossy().contains(char::is_control)
        {
            // It would add a line to the script.
            return Err(refused("a name, a folder or an argument holds a line break: rename it first"));
        }
        let script = NewScript { path, text, label: console.tile.label.clone() };
        script.refuse_another()?;
        Ok(script)
    }

    /// The script and its permission, which is for what we wrote, not for what is there now.
    fn publish(&self, script: &NewScript) -> Result<()> {
        if let Some(folder) = script.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Again: a download took its time since.
        script.refuse_another()?;
        files::write_atomically(&script.path, script.text.as_bytes())?;
        let held = self.app.machine.ports.hold(&script.path)?;
        let written = Script { text: script.text.clone().into_bytes(), is_cut: false };
        if Script::read(&held)?.text != written.text {
            return Err(refused(format!("{} changed as it was written", script.path.display())));
        }
        self.permit(&script.path, &held, &written)
    }
}

/// How many folders two absolute paths have in common, whatever their case on Windows: people type `d:\games`.
fn shared(a: &Path, b: &Path) -> usize {
    let identity = |part: Component| files::path_identity(part.as_ref());
    a.components().zip(b.components()).take_while(|(a, b)| identity(*a) == identity(*b)).count()
}

fn is_inside(path: &Path, folder: &Path) -> bool {
    shared(path, folder) == folder.components().count()
}

/// The way to `path` from the folder `from`. Both are absolute, on the same disk.
fn relative(path: &Path, from: &Path) -> PathBuf {
    let shared = shared(path, from);
    let up = from.components().skip(shared).map(|_| Component::ParentDir);
    up.chain(path.components().skip(shared)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_inside_another_by_its_whole_names() {
        let data = Path::new("/data");
        assert!(is_inside(Path::new("/data/ports/X"), data) && is_inside(data, data));
        assert!(!is_inside(Path::new("/data2/X"), data) && !is_inside(Path::new("/"), data));
        let way = relative(Path::new("/data/ports/X"), Path::new("/data/emu/snes9x"));
        assert_eq!(way, Path::new("../../ports/X"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_folder_typed_in_another_case_is_the_same_folder() {
        let (data, game) = (Path::new(r"D:\GameCore"), Path::new(r"d:\gamecore\ports\X"));
        assert!(is_inside(game, data) && !is_inside(data, game));
        assert_eq!(relative(game, Path::new(r"D:\GameCore\emu\snes9x")), Path::new(r"..\..\ports\X"));
    }
}
