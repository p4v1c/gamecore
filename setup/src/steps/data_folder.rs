//! The player's folder: made here, filled by the server at its first start, never deleted.

use std::{fs, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};

use crate::{
    record::Record,
    release::OF_THE_PLAYER,
    settings::Settings,
    system::{Said, Say, Step, SystemSetup},
};

pub struct DataFolder {
    pub system: Arc<dyn SystemSetup>,
}

impl DataFolder {
    /// Those that are there and belong to another account, as after a copy made by root: the server could
    /// write nothing in them.
    fn of_another(&self, settings: &Settings) -> Vec<PathBuf> {
        let is_apart = settings.data != settings.root;
        let own = Some(settings.data.clone()).filter(|_| is_apart);
        let inside = OF_THE_PLAYER.iter().map(|name| settings.data.join(name));
        let mut found: Vec<_> = own.into_iter().chain(inside).collect();
        found.retain(|folder| folder.is_dir() && !self.system.is_the_players(settings, folder));
        // It takes the others with it.
        if found.first() == Some(&settings.data) {
            found.truncate(1);
        }
        found
    }
}

impl Step for DataFolder {
    fn name(&self) -> &'static str {
        "data-folder"
    }

    fn label(&self) -> &'static str {
        "Folder for the games"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let config = settings.data.join("config");
        let missing = [&settings.data, &config].into_iter().find(|folder| !folder.is_dir());
        let mut plan: Vec<_> = missing.iter().map(|folder| format!("create {}", folder.display())).collect();
        for folder in self.of_another(settings) {
            plan.push(format!("give {} to {}", folder.display(), settings.player));
        }
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        // The web password and the tiles of the emulators are written in it before the server first runs, and
        // neither of them makes it: a missing folder is a disk that is not there.
        let config = settings.data.join("config");
        let made = if !settings.data.is_dir() {
            record.note(self.name(), "created", settings.data.to_string_lossy())?;
            Some(&settings.data)
        } else {
            Some(&config).filter(|config| !config.is_dir())
        };
        if let Some(made) = made {
            fs::create_dir_all(&config).with_context(|| config.display().to_string())?;
            self.system.give_to_player(settings, made)?;
        }
        for folder in self.of_another(settings) {
            // Refused by a disk that knows no accounts, where the player may write all the same.
            if let Err(error) = self.system.give_to_player(settings, &folder) {
                say(Said::Warning(format!("{} is not {}'s: {error:#}", folder.display(), settings.player)));
            }
        }
        Ok(())
    }

    fn undo(&self, _record: &Record, say: Say) -> Result<()> {
        say(Said::Line("the folder of the games is yours".to_owned()));
        Ok(())
    }
}
