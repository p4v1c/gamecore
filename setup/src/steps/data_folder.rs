//! The player's folder: made here, filled by the server at its first start, never deleted.

use std::{fs, sync::Arc};

use anyhow::{Context, Result};

use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step, SystemSetup},
};

pub struct DataFolder {
    pub system: Arc<dyn SystemSetup>,
}

impl Step for DataFolder {
    fn name(&self) -> &'static str {
        "data-folder"
    }

    fn label(&self) -> &'static str {
        "Folder for the games"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(if settings.data.is_dir() { vec![] } else { vec![format!("create {}", settings.data.display())] })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        record.note(self.name(), "created", settings.data.to_string_lossy())?;
        fs::create_dir_all(&settings.data).with_context(|| settings.data.display().to_string())?;
        self.system.give_to_player(settings, &settings.data)
    }

    fn undo(&self, _record: &Record, say: Say) -> Result<()> {
        say(Said::Line("the folder of the games is yours".to_owned()));
        Ok(())
    }
}
