//! The index that gives a new library its titles and covers without an account. The server builds it later
//! when this could not.

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use platform::files;

use super::gamecore;
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step, SystemSetup},
};

const NEEDED: u64 = 700_000_000;

pub struct MediaIndex {
    pub system: Arc<dyn SystemSetup>,
}

impl MediaIndex {
    fn is_there(settings: &Settings) -> bool {
        let index: PathBuf = settings.data.join("emu/gamescrape/launchbox.sqlite");
        fs::metadata(index).is_ok_and(|found| found.len() > 0)
    }
}

impl Step for MediaIndex {
    fn name(&self) -> &'static str {
        "media-index"
    }

    fn label(&self) -> &'static str {
        "Titles and covers"
    }

    fn weight(&self) -> u32 {
        8
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let is_wanted = settings.media_index && !Self::is_there(settings);
        Ok(if is_wanted {
            vec!["download the index of titles and covers (234 MB)".to_owned()]
        } else {
            vec![]
        })
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, say: Say) -> Result<()> {
        let free = files::disk_space(&settings.data)?.free;
        if free < NEEDED {
            bail!(
                "{} MB are free and {} are needed: GameCore builds it once there is room",
                free / 1_000_000,
                NEEDED / 1_000_000
            );
        }
        let mut command = gamecore(&*self.system, settings, &["build-media-index"])?;
        let answer = self
            .system
            .run(&mut command, Duration::from_secs(1800), &mut |line| say(Said::Line(line.to_owned())))
            .context("GameCore builds it later by itself")?;
        if !answer.is_success() {
            bail!("{}. GameCore builds it later by itself", answer.complaint());
        }
        if !Self::is_there(settings) {
            bail!("nothing was written. GameCore builds it later by itself");
        }
        Ok(())
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}
