//! `config/discord.json`: on or off, and whether an account is signed in. Off by default.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::state;
use crate::{
    App,
    foundation::{Event, errors::Result, json_store::JsonStore, paths::Paths},
};

/// An old disk may first have to spin up.
const LIMIT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub enabled: bool,
    /// What Discord's own page last showed, for Settings to say.
    pub signed_in: bool,
    #[serde(flatten)]
    others: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Known {
    pub enabled: bool,
    pub signed_in: bool,
}

pub struct Switches {
    file: JsonStore<File>,
    /// As last read or written: who connects to `/ws` is answered without a look at the disk.
    known: Mutex<Known>,
}

impl Switches {
    pub fn new(paths: &Paths) -> Self {
        Self { file: JsonStore::new(paths.config_file("discord.json"), |_| {}), known: Mutex::default() }
    }

    pub fn known(&self) -> Known {
        *self.lock()
    }

    fn lock(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks.
    fn look(&self) {
        let file = self.file.read();
        *self.lock() = Known { enabled: file.enabled, signed_in: file.signed_in };
    }
}

/// A disk that hangs gives what was known before.
pub async fn read(app: &App) -> Known {
    let of_worker = app.clone();
    let read = app.workers.run("the Discord settings", LIMIT, move || {
        of_worker.discord.switches.look();
        Result::Ok(())
    });
    if let Err(error) = read.await {
        log::warn!("the settings of Discord cannot be read: {}", error.words());
    }
    app.discord.switches.known()
}

pub async fn change(app: &App, change: impl FnOnce(&mut File) + Send + 'static) -> Result<()> {
    let of_worker = app.clone();
    let work = move || {
        let switches = &of_worker.discord.switches;
        switches.file.change(|file| {
            change(file);
            Ok(())
        })?;
        switches.look();
        Result::Ok(())
    };
    app.workers.run("the Discord settings", LIMIT, work).await
}

/// A page that connected before this was told that all is off.
pub async fn read_at_start(app: App) {
    let before = app.discord.switches.known();
    if read(&app).await != before {
        app.events.send(&Event::DiscordState(state(&app)));
    }
}
