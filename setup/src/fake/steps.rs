//! A step that changes one line of a file, `pc.txt`, for the tests of the engine.

use std::{fs, path::PathBuf};

use anyhow::{Result, bail};

use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

/// The PC before: what the file holds. After: `ours`.
#[derive(Debug, Clone)]
pub struct FakeStep {
    pub name: &'static str,
    pub file: PathBuf,
    pub is_core: bool,
    pub is_console_only: bool,
    pub replaces_the_desktop: bool,
    pub fails: bool,
}

impl FakeStep {
    pub fn new(name: &'static str, folder: &std::path::Path) -> Self {
        Self {
            name,
            file: folder.join(name),
            is_core: true,
            is_console_only: false,
            replaces_the_desktop: false,
            fails: false,
        }
    }

    fn present(&self) -> Option<String> {
        fs::read_to_string(&self.file).ok()
    }
}

impl Step for FakeStep {
    fn name(&self) -> &'static str {
        self.name
    }

    fn label(&self) -> &'static str {
        self.name
    }

    fn is_core(&self) -> bool {
        self.is_core
    }

    fn is_console_only(&self) -> bool {
        self.is_console_only
    }

    fn replaces_the_desktop(&self) -> bool {
        self.replaces_the_desktop
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let is_ours = self.present().as_deref() == Some("ours");
        Ok(if is_ours { vec![] } else { vec![format!("change {}", self.name)] })
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        record.note(self.name, "value", self.present())?;
        if self.fails {
            bail!("no luck");
        }
        Ok(fs::write(&self.file, "ours")?)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        if self.fails {
            bail!("no luck");
        }
        match record.step(self.name).and_then(|noted| noted.get("value")?.as_str()) {
            Some(before) => fs::write(&self.file, before)?,
            None => fs::remove_file(&self.file)?,
        }
        Ok(())
    }
}
