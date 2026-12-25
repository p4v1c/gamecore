//! What every feature gets: the folders, the PC, the bus, and one field per feature.
//!
//! Nothing here is global, so a test builds an `App` on a temporary folder and a fake PC.

use std::{ops::Deref, sync::Arc};

use platform::{Machine, roots::Roots};
use tokio_util::sync::CancellationToken;

use crate::{
    addons, auth, bezels, bios, boot, controllers, discord, emulators,
    foundation::worker::Workers,
    foundation::{config::Config, database::Database, download::Downloader, events::Events, paths::Paths},
    launch, library, media, packs, power, profiles, settings, themes, update,
};

/// Cheap to clone.
#[derive(Clone)]
pub struct App(Arc<AppParts>);

pub struct AppParts {
    pub paths: Paths,
    pub config: Config,
    pub machine: Machine,
    pub db: Database,
    pub events: Events,
    pub http: Downloader,
    pub workers: Workers,
    pub boot: boot::Steps,
    /// Cancelled when the server stops.
    pub stopping: CancellationToken,

    pub addons: addons::State,
    pub auth: auth::State,
    pub bezels: bezels::State,
    pub bios: bios::State,
    pub controllers: controllers::State,
    pub discord: discord::State,
    pub emulators: emulators::State,
    pub launch: launch::State,
    pub library: library::State,
    pub media: media::State,
    pub packs: packs::State,
    pub power: power::State,
    pub profiles: profiles::State,
    pub settings: settings::State,
    pub themes: themes::State,
    pub update: update::State,
}

impl App {
    /// For tests: what GitHub answers changes with every release. To be called before the app is shared.
    #[cfg(feature = "fake")]
    pub fn without_network(mut self) -> Self {
        if let Some(parts) = Arc::get_mut(&mut self.0) {
            parts.http = Downloader::to_nobody();
        }
        self
    }

    /// Reads nothing and starts nothing: `boot` does.
    pub fn new(roots: Roots, config: Config, machine: Machine) -> Self {
        let paths = Paths::new(roots);
        Self(Arc::new(AppParts {
            db: Database::new(paths.config_file("playtime.db")),
            events: Events::default(),
            http: Downloader::new(&config.version),
            workers: Workers::default(),
            boot: boot::Steps::default(),
            stopping: CancellationToken::new(),
            addons: addons::State::new(&paths),
            auth: auth::State::new(&paths),
            bezels: bezels::State::new(&paths),
            bios: bios::State::new(&paths),
            controllers: controllers::State::new(&paths),
            discord: discord::State::new(&paths),
            emulators: emulators::State::new(&paths),
            launch: launch::State::new(&paths),
            library: library::State::new(&paths),
            media: media::State::new(&paths),
            packs: packs::State::new(&paths),
            power: power::State::new(&paths),
            profiles: profiles::State::new(&paths),
            settings: settings::State::new(&paths),
            themes: themes::State::new(&paths),
            update: update::State::new(&paths),
            paths,
            config,
            machine,
        }))
    }
}

impl Deref for App {
    type Target = AppParts;

    fn deref(&self) -> &AppParts {
        &self.0
    }
}
