//! Who plays here: profiles, their play time, their saves, and the settings of one game. Spec 04.

mod declared_saves;
mod game_settings;
mod late_saves;
mod pack_paths;
mod people;
mod placement;
mod playtime;
mod playtime_repair;
mod presets;
mod profile;
mod routes;
mod save_folders;
mod save_options;
mod settings_panel;
mod settings_text;
#[cfg(test)]
mod testing;

use std::{fs, io, path::Path, sync::Arc};

use tokio::sync::Mutex;

use crate::{
    foundation::{json_store::JsonStore, paths::Paths},
    server::Task,
};

pub use declared_saves::has_separate_saves;
pub use game_settings::apply_game_settings;
pub use late_saves::wait_late_saves;
pub use people::{active, remember_theme};
pub use placement::{Placement, place_saves, release_leftovers, release_saves};
pub use playtime::{PlayRow, Scope, add_playtime, playtime};
pub use playtime_repair::repair_playtime;
pub use profile::{Profile, ProfilePad};
pub use routes::routes;

pub struct State {
    people: JsonStore<profile::Book>,
    /// Whose saves are placed where.
    placed: JsonStore<placement::Ledger>,
    /// The first profile's options, while another one plays.
    own_values: JsonStore<save_options::OwnValues>,
    /// Held while saves move.
    moves: Arc<Mutex<()>>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        let saves = paths.profile_saves();
        Self {
            people: JsonStore::new(paths.profiles().join("profiles.json"), profile::Book::repair),
            placed: JsonStore::new(saves.join(".placed.json"), |_| {}),
            own_values: JsonStore::new(saves.join(".primary.json"), |_| {}),
            moves: Arc::default(),
        }
    }
}

/// Not its parents: they are missing only when the player's disk is unplugged. Two requests may come at once.
fn make_folder(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}
