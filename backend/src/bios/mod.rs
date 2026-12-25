//! Which BIOS files are there, and the folder where dropped files are filed by content. Spec 07 §1.10,
//! §1.11.
//!
//! These files are the player's own. GameCore never says where to find one.

mod check;
mod identify;
mod intake;
mod place;
mod routes;
mod watch;
mod zip_file;

use serde_json::{Map, Value, json};

use crate::{
    App,
    foundation::{PackId, errors::Result, paths::Paths},
    packs,
    server::Task,
};

pub use check::folder_of;
pub use place::Outcome;
pub use routes::routes;

#[derive(Default)]
pub struct State {
    hashes: check::Hashes,
    folder: watch::Folder,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    vec![Task::new("the bios folder", watch::run)]
}

/// `{"ok": bool | null, "systems": {id: status}}` for `GET /sysinfo`. `null`: could not tell. Blocks.
pub fn summary(app: &App) -> Value {
    let report = || -> Result<Value> {
        let packs: Vec<_> = packs::every_pack(app)?.into_iter().map(|listed| listed.pack).collect();
        let consoles = check::report(app, &packs, &|_| false);
        let is_ok = consoles.iter().all(|console| console.status == check::Status::Ok);
        let systems: Map<String, Value> =
            consoles.iter().map(|it| (it.id.as_str().to_owned(), json!(it.status))).collect();
        Ok(json!({"ok": is_ok, "systems": systems}))
    };
    report().unwrap_or_else(|error| {
        log::warn!("bios: the files could not be checked: {}", error.words());
        json!({"ok": null, "systems": {}})
    })
}

/// The sentence that refuses a launch: a needed file is absent, or files are being filed. Blocks.
///
/// A pack nobody knows refuses nothing: a check that cannot run costs a game that starts.
pub fn launch_blocker(app: &App, pack: &PackId) -> Option<String> {
    let pack = packs::pack(app, pack)?;
    let installing = app.bios.folder.installing();
    let owner = pack.shares_emulator.as_ref().unwrap_or(&pack.id);
    if !installing.is_empty() && [pack.id.as_str(), owner.as_str()].contains(&installing.as_str()) {
        return Some("Its firmware is being installed. Start the game again in a minute.".into());
    }
    check::missing_sentence(app, &pack)
}

#[cfg(test)]
mod tests;
