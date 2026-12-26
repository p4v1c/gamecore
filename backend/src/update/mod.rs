//! A newer GameCore: is there one, and start `gamecore-setup update`. Spec 11 §4.5, 08 §2.3.
//!
//! The replacement itself is not here: it ends this server. `gamecore-setup` does it, and leaves how it ended
//! in the installer's folder.

mod check;
mod deliver;
mod routes;
mod run;

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    App,
    foundation::{errors::Result, json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use routes::routes;

/// `config/update.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Delivered {
    /// The version whose themes and tiles are in the player's folder.
    version: String,
    /// Each comes once: one the player deleted stays away.
    bezels: BTreeSet<String>,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

pub struct State {
    is_running: AtomicBool,
    delivered: JsonStore<Delivered>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        let delivered = JsonStore::new(paths.config_file("update.json"), |_| {});
        Self { is_running: AtomicBool::new(false), delivered }
    }

    /// `false`: there is one already. Asked and taken in one step, or two pages would start two.
    fn begin(&self) -> bool {
        !self.is_running.swap(true, Ordering::SeqCst)
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("after an update", deliver_once)]
}

async fn deliver_once(app: App) {
    let inside = app.clone();
    let done = app.workers.run("update", Duration::from_secs(300), move || deliver(&inside)).await;
    if let Err(error) = done {
        // The themes and the grid the player had still work. Tried again at the next start.
        log::warn!("the news of this version are not all in place: {}", error.words());
    }
}

/// Brings the themes and the tiles of this version to the player's folder, the first time it runs. Done here
/// and not by the updater, which is an administrator: the files must belong to the player. Blocks.
pub fn deliver(app: &App) -> Result<()> {
    if app.update.delivered.read().version == app.config.version {
        return Ok(());
    }
    let shipped = app.paths.roots().root.join("themes");
    let changed = deliver::themes(&shipped, &app.paths.themes())?;
    if !changed.is_empty() {
        log::info!("themes brought by {}: {}", app.config.version, changed.join(", "));
        app.events.send(&crate::foundation::Event::ThemeChanged { active: crate::themes::active(app) });
    }
    if let Err(error) = crate::emulators::bring_former_programs(app) {
        // Its tile then says that it is not installed, and the settings page installs it.
        log::warn!("a program of the version before was not brought: {}", error.words());
    }
    for remark in crate::packs::merge_grid(app)? {
        log::info!("{remark}");
    }
    let shipped = crate::packs::shipped_bezels(app);
    let had = &app.update.delivered.read().bezels;
    for (name, picture) in shipped.iter().filter(|(name, _)| !had.contains(name)) {
        deliver::missing_file(picture, &app.paths.overlays().join(name))?;
    }
    app.update.delivered.change(|delivered| {
        delivered.bezels.extend(shipped.into_iter().map(|(name, _)| name));
        delivered.version.clone_from(&app.config.version);
        Ok(())
    })
}

#[cfg(test)]
mod tests;
