//! The settings of an emulator, as they were when it was asked to leave. Spec 05 §1.6.
//!
//! It writes them again as it read them at its start: a pad plugged in during the game would have no buttons
//! in the next one. Ended by force, it writes nothing.

use std::{path::PathBuf, sync::Arc, time::Duration};

use platform::files;

use crate::{
    App,
    controllers::{self, ConnectedPad},
    foundation::{Error, PackId},
    launch::sessions::Session,
    packs,
};

const LIMIT: Duration = Duration::from_secs(5);

pub struct KeptSettings {
    files: Vec<(PathBuf, Vec<u8>)>,
    /// `None`: one was still waiting to be written there.
    pads: Option<Vec<ConnectedPad>>,
}

impl KeptSettings {
    /// `None`: GameCore writes no settings for this emulator.
    pub async fn of(app: &App, session: &Arc<Session>) -> Option<Self> {
        let pack = session.plan.pack.as_ref()?.id.clone();
        // Without a wait: only whether one is late.
        let is_settled = controllers::await_profiled(app, Duration::ZERO).await.is_empty();
        let pads = is_settled.then(|| controllers::pads(app));
        let of_worker = app.clone();
        let read = app.workers.run("settings files", LIMIT, move || Ok::<_, Error>(read(&of_worker, &pack)));
        let files = read.await.ok().filter(|files| !files.is_empty())?;
        Some(Self { files, pads })
    }

    #[cfg(test)]
    pub fn of_files(paths: Vec<PathBuf>) -> Self {
        Self { files: contents(paths.into_iter()), pads: Some(Vec::new()) }
    }

    /// Before the saves are given back: the folder of the profile's saves is in the same file.
    pub async fn put_back(self, app: &App) {
        let (of_worker, files) = (app.clone(), self.files);
        let written = app.workers.run("settings files", LIMIT, move || {
            let _alone = packs::settings_alone(&of_worker);
            for (path, bytes) in files {
                if files::read_shared(&path).is_ok_and(|now| now != bytes) {
                    files::write_atomically(&path, &bytes)?;
                }
            }
            Ok::<_, std::io::Error>(())
        });
        if let Err(error) = written.await {
            log::error!("the settings of the emulator were not put back: {}", error.words());
        }
        // One came or left meanwhile, and what was written for it is gone.
        if self.pads != Some(controllers::pads(app)) {
            controllers::request_reprofile(app);
        }
    }
}

fn read(app: &App, pack: &PackId) -> Vec<(PathBuf, Vec<u8>)> {
    let Some(pack) = packs::owner(app, pack) else { return Vec::new() };
    let (Some(folder), Some(pads)) = (packs::config_folder(app, &pack), &pack.controllers) else {
        return Vec::new();
    };
    let paths = pads.target.iter().map(|target| folder.join(target));
    contents(paths)
}

/// Those that can be read.
fn contents(paths: impl Iterator<Item = PathBuf>) -> Vec<(PathBuf, Vec<u8>)> {
    paths.filter_map(|path| Some((path.clone(), files::read_shared(&path).ok()?))).collect()
}
