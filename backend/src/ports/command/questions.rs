//! Showing what a file runs, and allowing exactly what was shown.

use std::{fs::File, path::Path, sync::LazyLock};

use platform::PortPermission;
use regex::Regex;
use serde_json::Value;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use super::{
    Desk, refused,
    shelf::{State, is_shortcut},
};
use crate::{
    foundation::{errors::Result, json_store::JsonStore},
    ports::{
        permission::{Allowed, Script, allowed_files, hex, key, list_file},
        plan::name_of,
    },
};

/// Past this many lines nobody reads any more, they only scroll by.
const SHOWN_LINES: usize = 100;
const TAB: &str = "    ";
const WARNING: &str = "Allow it only if you made it, or if you trust the person it comes from:
it can do anything on this PC.";

/// `line` with nothing left to hide behind: no control character (some write over the line before), no run of
/// blanks that pushes the rest off the screen.
pub fn plain(line: &str) -> String {
    #[allow(clippy::expect_used)]
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(" {12,}").expect("a constant pattern"));
    let mut shown = String::new();
    for letter in line.replace('\t', TAB).chars() {
        let group = letter.general_category_group();
        if letter != ' ' && matches!(group, GeneralCategoryGroup::Other | GeneralCategoryGroup::Separator) {
            shown.push_str(&format!("<{:x}>", u32::from(letter)));
        } else {
            shown.push(letter);
        }
    }
    BLANKS.replace_all(&shown, "   (blank)   ").into_owned()
}

impl Desk<'_> {
    /// One question per waiting file.
    pub fn ask_about_waiting(&mut self) -> Result<u8> {
        let waiting: Vec<_> =
            self.entries().into_iter().filter(|entry| entry.state != State::Allowed).collect();
        self.say("GameCore: games waiting for your permission\n")?;
        if waiting.is_empty() {
            let suffix = self.app.machine.ports.suffix();
            self.say(format!(
                "None. A game waits here once its {suffix} file is in the folder of its console:\n{}",
                self.folder_of_a_console()
            ))?;
        }
        let mut code = 0;
        for (index, entry) in waiting.iter().enumerate() {
            write!(self.out, "{} of {}. ", index + 1, waiting.len())?;
            // The next ones still get their question.
            if let Err(error) = self.offer(&entry.path) {
                self.say(error.words())?;
                code = 1;
            }
            self.say("")?;
        }
        Ok(code)
    }

    pub fn allow(&mut self, names: &[String]) -> Result<()> {
        for name in names {
            let path = self.find(name)?;
            if self.is_allowed(&path) {
                self.say(format!("{} is already allowed.", plain(&name_of(&path))))?;
            } else {
                self.offer(&path)?;
            }
        }
        Ok(())
    }

    /// Shows what the file runs, asks, and allows exactly what was shown.
    fn offer(&mut self, path: &Path) -> Result<()> {
        let name = name_of(path);
        let label = self.console_of(path).map(|console| console.tile.label.clone()).unwrap_or_default();
        let was_allowed = allowed_files(&self.app.paths).contains_key(&key(path));
        let what = if was_allowed { "it changed since you allowed it." } else { "a new file." };
        self.say(format!("“{}”, for {label}: {what}", plain(&name)))?;
        if let Some(fault) = self.app.machine.ports.name_fault(&name) {
            return Err(refused(fault));
        }
        let held = self.app.machine.ports.hold(path)?;
        let script = Script::read(&held)?;
        if script.is_cut {
            return Err(refused("It is too big to be a script. It stays out of the library."));
        }
        self.show(&self.lines_of(path, &script)?)?;
        if !self.ask("Let GameCore start it?")? {
            return self.say("Not allowed. It stays out of the library.");
        }
        // Linux cannot keep others from writing.
        if !Script::open(path).is_ok_and(|now| now.text == script.text) {
            return Err(refused(format!("{name} changed while you read it. It stays out of the library.")));
        }
        self.permit(path, &held, &script)?;
        self.say("Allowed. It is in the library.")
    }

    fn lines_of(&self, path: &Path, script: &Script) -> Result<Vec<String>> {
        if is_shortcut(path) {
            return self.app.machine.ports.shortcut(path).map_err(|error| {
                log::debug!("{}: {error}", path.display());
                refused("Windows cannot read this shortcut. It stays out of the library.")
            });
        }
        let text = String::from_utf8_lossy(&script.text);
        Ok(text.trim_start_matches('\u{feff}').lines().map(str::to_owned).collect())
    }

    fn show(&mut self, lines: &[String]) -> Result<()> {
        self.say("It runs:\n")?;
        for line in lines.iter().take(SHOWN_LINES) {
            self.say(format!("    {}", plain(line)))?;
        }
        if let Some(more @ 1..) = lines.len().checked_sub(SHOWN_LINES) {
            let editor = if self.is_on_windows() { "Notepad" } else { "an editor" };
            self.say(format!("    ({more} more lines. Read them in {editor} before you answer.)"))?;
        }
        self.say(format!("\n{WARNING}"))
    }

    /// `held` is the file at `path`, opened, and `script` what is in it.
    pub fn permit(&self, path: &Path, held: &File, script: &Script) -> Result<()> {
        match self.app.machine.ports.permission(path)? {
            PortPermission::IfListed => self.write_list(&key(path), Some(hex(&script.sha256()))),
            _ => self.set_permission(path, held, true),
        }
    }

    fn set_permission(&self, path: &Path, held: &File, is_given: bool) -> Result<()> {
        let ports = &self.app.machine.ports;
        let asked = ports.give_permission(path, held, is_given);
        if (ports.permission(path)? == PortPermission::Allowed) == is_given {
            return Ok(());
        }
        let why = asked.err().map(|error| format!(" ({error})")).unwrap_or_default();
        Err(refused(format!("the permission of {} could not be changed{why}", path.display())))
    }

    /// `None` takes the permission back.
    fn write_list(&self, key: &str, sha256: Option<String>) -> Result<()> {
        let list: JsonStore<Allowed> = JsonStore::new(list_file(&self.app.paths), |allowed| {
            allowed.retain(|_, sha256| sha256.is_string());
            allowed.sort_keys();
        });
        list.change(|allowed| {
            match sha256 {
                Some(sha256) => allowed.insert(key.to_owned(), Value::String(sha256)),
                None => allowed.shift_remove(key),
            };
            Ok(())
        })
    }

    pub fn remove(&mut self, names: &[String]) -> Result<()> {
        for name in names {
            self.withdraw(name)?;
            self.say(format!(
                "GameCore no longer starts {}. The game and its saves are still on this PC, in {} for one \
                 GameCore downloaded.",
                plain(name),
                self.app.paths.ports().display()
            ))?;
        }
        Ok(())
    }

    /// `name` as `list` gives it, or a path. On a list the file itself may be gone.
    fn withdraw(&self, name: &str) -> Result<()> {
        let listed = allowed_files(&self.app.paths);
        let keys = [name.replace('\\', "/").to_lowercase(), key(&std::path::absolute(name)?)];
        let key = keys.iter().find(|key| listed.contains_key(*key));
        if let Some(key) = key {
            self.write_list(key, None)?;
        }
        match self.find(name) {
            Ok(path) if self.is_allowed(&path) => {
                self.set_permission(&path, &self.app.machine.ports.hold(&path)?, false)
            }
            _ if key.is_some() => Ok(()),
            _ => Err(refused(format!("{name} is not an allowed game. See gamecore-port list."))),
        }
    }
}
