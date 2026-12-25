//! `config/app-volumes.json`: the levels the player gave, where the system does not keep them by program
//! (`Audio::keeps_levels`). The Windows edition in Python has the same file.

use std::{
    collections::{BTreeMap, HashSet},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use platform::{AudioLevel, LevelChange, SoundStream};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use super::{
    LIMIT,
    programs::{OTHER, owner},
};
use crate::{
    App,
    foundation::{errors::Result, json_store::JsonStore, paths::Paths},
};

/// ponytail: a level may come this late to a program that starts: at one second, a muted Discord was heard.
/// Windows can call back for a new session (`IAudioSessionNotification`), if this is still heard.
const LOOK_EVERY: Duration = Duration::from_millis(200);
const FULL: Level = Level { volume: 100, muted: false };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Level {
    volume: u8,
    muted: bool,
}

pub struct Kept {
    file: JsonStore<BTreeMap<String, Level>>,
    /// The streams that have been given their level, with whose they were: the player may change it elsewhere.
    settled: Mutex<HashSet<(String, String)>>,
}

impl Kept {
    pub fn new(paths: &Paths) -> Self {
        let repair = |levels: &mut BTreeMap<String, Level>| {
            levels.values_mut().for_each(|level| level.volume = level.volume.min(100));
        };
        Self {
            file: JsonStore::new(paths.config_file("app-volumes.json"), repair),
            settled: Mutex::default(),
        }
    }

    /// A full disk is only said: the program obeys all the same. Blocks.
    pub fn remember(&self, app: &App, streams: &[SoundStream], id: &str, level: AudioLevel) {
        if self.file.read().is_empty() {
            // The first level ever kept: what plays already stays as it is.
            let present = streams.iter().map(|stream| (stream.id.clone(), owner(app, stream)));
            *self.settled.lock().unwrap_or_else(PoisonError::into_inner) = present.collect();
        }
        let level = Level { volume: level.percent, muted: level.muted };
        let written = self.file.change(|levels| {
            levels.insert(id.to_owned(), level);
            Ok(())
        });
        if let Err(error) = written {
            log::warn!("the level of {id} is not kept: {}", error.words());
        }
    }
}

/// Gives each program that starts the level it had.
pub async fn bring_back(app: App) {
    if app.machine.audio.keeps_levels() {
        return;
    }
    loop {
        // Not in the middle of a change: the level would be the one before it.
        let in_order = app.settings.audio.changes.lock().await;
        let of_worker = app.clone();
        if let Err(error) = app.workers.run("audio", LIMIT, move || settle(&of_worker)).await {
            log::debug!("the levels of the programs are not put back: {}", error.words());
        }
        drop(in_order);
        sleep(LOOK_EVERY).await;
    }
}

/// Blocks.
pub fn settle(app: &App) -> Result<()> {
    let kept = &app.settings.audio.kept;
    let levels = kept.file.read();
    if levels.is_empty() {
        // Never used here: what the system remembers is left alone.
        return Ok(());
    }
    let streams = app.machine.audio.streams()?;
    let mut settled = kept.settled.lock().unwrap_or_else(PoisonError::into_inner);
    let mut now = HashSet::new();
    for stream in streams {
        let owner = owner(app, &stream);
        if owner.starts_with(OTHER) {
            continue;
        }
        // The interface too: it is never in the file, and starts with the level Discord had.
        let Level { volume, muted } = levels.get(&owner).copied().unwrap_or(FULL);
        let key = (stream.id, owner);
        if !settled.contains(&key) && stream.level != (AudioLevel { percent: volume, muted }) {
            let change = LevelChange { percent: Some(volume), muted: Some(muted) };
            if let Err(error) = app.machine.audio.set_stream(&key.0, change) {
                // The others still get theirs, and this one is tried again.
                log::debug!("the level of {} is not put back: {error}", key.1);
                continue;
            }
        }
        now.insert(key);
    }
    *settled = now;
    Ok(())
}
