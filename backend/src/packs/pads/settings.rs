//! The settings files of one emulator while a pad is written in them: read when they are asked for, changed
//! in memory, written together at the end.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use platform::{Os, files};

use super::super::{Pack, backup, pack::is_inside, seed};
use crate::{
    App,
    foundation::{errors::Result, worker::Deadline},
};

/// The copy of an emulator's settings from before GameCore wrote a pad in them.
pub(super) const BACKUP: &str = "bak-ctrlmodel";

/// A name of a file is relative to `config.dest`, with `/`.
pub struct Settings<'a> {
    app: &'a App,
    /// The one that owns the emulator: `controllers.multitap`, `controllers.pad_type`.
    pub pack: &'a Pack,
    folder: PathBuf,
    files: BTreeMap<String, File>,
}

#[derive(Default)]
struct File {
    /// `None`: it was not there.
    before: Option<String>,
    now: Option<String>,
}

pub(super) enum Write {
    Done,
    Same,
    TooLate,
}

#[cfg_attr(not(test), allow(dead_code, reason = "until the first pack that asks for it"))]
impl<'a> Settings<'a> {
    /// `None`: the emulator has no settings folder yet, so it was never installed.
    pub(super) fn of(app: &'a App, pack: &'a Pack) -> Option<Self> {
        let folder = seed::config_folder(app, pack).filter(|folder| folder.is_dir())?;
        Some(Self { app, pack, folder, files: BTreeMap::new() })
    }

    pub fn system(&self) -> Os {
        self.app.machine.capabilities.system
    }

    /// The first file of `controllers.target`.
    pub fn target(&self) -> Result<String> {
        let target = self.pack.controllers.as_ref().and_then(|pads| pads.target.first());
        Ok(target.ok_or_else(|| anyhow::anyhow!("{}: no controllers.target", self.pack.id))?.clone())
    }

    /// The text as it will be written. `None`: there is no such file.
    pub fn read(&mut self, name: &str) -> Result<Option<&str>> {
        Ok(self.file(name)?.now.as_deref())
    }

    /// Changes a file, or makes a new one. Nothing is on the disk before the end.
    pub fn write(&mut self, name: &str, text: String) -> Result<()> {
        self.file(name)?.now = Some(text);
        Ok(())
    }

    /// Changes a file that is there. `false`: it is not.
    pub fn change(&mut self, name: &str, new: impl FnOnce(&str) -> Result<String>) -> Result<bool> {
        let file = self.file(name)?;
        let Some(text) = &file.now else { return Ok(false) };
        file.now = Some(new(text)?);
        Ok(true)
    }

    /// The pack's own first settings, as an install writes them. `None`: the pack has no such file.
    pub fn seed(&self, name: &str) -> Result<Option<String>> {
        seed::seed_text(self.app, self.pack, Path::new(name))
    }

    fn file(&mut self, name: &str) -> Result<&mut File> {
        if !self.files.contains_key(name) {
            if !is_inside(name) {
                return Err(anyhow::anyhow!("{}: {name} is outside its settings", self.pack.id).into());
            }
            let path = self.folder.join(name);
            let before = match files::read_shared(&path) {
                Ok(bytes) => Some(
                    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{}: not text", path.display()))?,
                ),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(anyhow::anyhow!("{}: {error}", path.display()).into()),
            };
            self.files.insert(name.to_owned(), File { now: before.clone(), before });
        }
        Ok(self.files.entry(name.to_owned()).or_default())
    }

    fn changed(&self) -> impl Iterator<Item = (PathBuf, &File, &str)> {
        let changed = self.files.iter().filter(|(_, file)| file.now != file.before);
        changed.filter_map(|(name, file)| Some((self.folder.join(name), file, file.now.as_deref()?)))
    }

    pub(super) fn is_changed(&self) -> bool {
        self.changed().next().is_some()
    }

    /// All of them or, once the time is over, none. `settings_alone` is held by the caller.
    pub(super) fn save(&self, deadline: &Deadline) -> Result<Write> {
        if !self.is_changed() {
            return Ok(Write::Same);
        }
        for (path, _, _) in self.changed() {
            seed::check_place(self.app, path.parent().unwrap_or(&self.folder))?;
        }
        let written = deadline.commit(|| -> Result<()> {
            // The copies first: a disk that is full then stops this before anything has changed.
            for (path, file, _) in self.changed() {
                match &file.before {
                    Some(before) => backup::keep_first(&path, BACKUP, before.as_bytes())?,
                    None => fs::create_dir_all(path.parent().unwrap_or(&self.folder))?,
                }
            }
            for (path, _, now) in self.changed() {
                files::write_atomically(&path, now.as_bytes())?;
            }
            Ok(())
        });
        Ok(match written.transpose()? {
            Some(()) => Write::Done,
            None => Write::TooLate,
        })
    }
}
