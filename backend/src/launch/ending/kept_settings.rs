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
    launch::{cover::places, sessions::Session},
    packs,
};

const LIMIT: Duration = Duration::from_secs(5);

pub struct KeptSettings {
    files: Vec<(PathBuf, Vec<u8>)>,
    pads: Vec<ConnectedPad>,
}

impl KeptSettings {
    /// `None`: GameCore writes no settings for this emulator.
    pub async fn of(app: &App, session: &Arc<Session>) -> Option<Self> {
        let pack = session.plan.pack.as_ref()?.id.clone();
        let (of_worker, pads) = (app.clone(), controllers::pads(app));
        let read = app.workers.run("settings files", LIMIT, move || Ok::<_, Error>(read(&of_worker, &pack)));
        let files = read.await.ok().filter(|files| !files.is_empty())?;
        Some(Self { files, pads })
    }

    #[cfg(test)]
    pub fn of_files(paths: Vec<PathBuf>) -> Self {
        Self { files: contents(paths.into_iter()), pads: Vec::new() }
    }

    /// Before the saves are given back: the folder of the profile's saves is in the same file.
    pub async fn put_back(self, app: &App) {
        let files = self.files;
        let written = app.workers.run("settings files", LIMIT, move || {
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
        if controllers::pads(app) != self.pads {
            controllers::request_reprofile(app);
        }
    }
}

fn read(app: &App, pack: &PackId) -> Vec<(PathBuf, Vec<u8>)> {
    let Some(pack) = packs::owner(app, pack) else { return Vec::new() };
    let (Some(config), Some(pads)) = (&pack.config, &pack.controllers) else { return Vec::new() };
    let folder = PathBuf::from(app.machine.programs.expand(&config.dest, &places(app, &pack)));
    let paths = pads.target.iter().map(|target| folder.join(target));
    contents(paths)
}

/// Those that can be read.
fn contents(paths: impl Iterator<Item = PathBuf>) -> Vec<(PathBuf, Vec<u8>)> {
    paths.filter_map(|path| Some((path.clone(), files::read_shared(&path).ok()?))).collect()
}
