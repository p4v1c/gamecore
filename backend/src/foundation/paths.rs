//! Where everything is. The only module that joins a folder to a root. Spec 01 §3.1, §3.7.

use std::{
    env::consts::EXE_SUFFIX,
    path::{Component, Path, PathBuf},
};

use axum::http::StatusCode;
use platform::{files, roots::Roots};

use super::{
    errors::{Error, Result},
    text,
};

/// The folder names are on every installed PC: they never change.
#[derive(Debug, Clone)]
pub struct Paths(Roots);

macro_rules! folders {
    ($root:ident: $($(#[$doc:meta])* $name:ident = $path:literal),+ $(,)?) => {
        $($(#[$doc])* pub fn $name(&self) -> PathBuf { self.0.$root.join($path) })+
    };
}

impl Paths {
    pub fn new(roots: Roots) -> Self {
        Self(roots)
    }

    pub fn roots(&self) -> &Roots {
        &self.0
    }

    folders! { data:
        config = "config",
        /// One folder per system.
        roms = "emu",
        covers = "emu/covers",
        media = "emu/gamemedia",
        /// The LaunchBox index.
        media_index = "emu/gamescrape",
        metadata = "emu/metadata",
        /// `<profile>/<pack>/`: the saves of every profile but the first.
        profile_saves = "emu/profile-saves",
        themes = "config/themes",
        per_game = "config/per-game",
        profiles = "config/profiles",
        /// Packs of the owner.
        local_packs = "config/catalog.d",
        /// Packs of the signed channel.
        remote_packs = "catalog-ota",
        logos = "assets/logos",
        art = "assets/art",
        overlays = "assets/overlays",
        /// Links to external disks, one per label.
        volumes = "volumes",
        bios = "bios",
        logs = "logs",
        addons = "addons",
        emulators = "emulators",
        ports = "ports",
    }

    folders! { root:
        shipped_packs = "catalog",
        /// `gamecontrollerdb.txt`, `known_bios.json`.
        shipped_data = "backend/data",
        /// The built interface.
        interface = "frontend/dist",
        /// The names other programs call: `gamecore-addon`, `gamecore-emu`.
        commands = "install/bin",
    }

    /// What installs, updates and removes GameCore and its addons.
    pub fn setup_program(&self) -> PathBuf {
        self.0.root.join("bin").join(format!("gamecore-setup{EXE_SUFFIX}"))
    }

    /// The program that shows GameCore's windows, under the name of each system.
    ///
    /// # Errors
    /// It is not there, in a sentence for the player.
    pub fn shell_program(&self) -> Result<PathBuf> {
        let places = ["shell/GameCore", "shell/GameCore.exe"].map(|name| self.0.root.join(name));
        places.into_iter().find(|program| program.is_file()).ok_or_else(|| {
            let sentence = "GameCore’s browser is missing from this install. Update GameCore.";
            Error::refused(StatusCode::FAILED_DEPENDENCY, sentence)
        })
    }

    /// A file of `config/`.
    pub fn config_file(&self, name: &str) -> PathBuf {
        self.config().join(name)
    }

    /// A path of `systems.json` or `apps.json`: empty is none, relative is under the player's folder.
    pub fn resolve_data_path(&self, written: &str) -> Option<PathBuf> {
        let written = written.trim();
        // An absolute path replaces the root in a join.
        (!written.is_empty()).then(|| self.0.data.join(written))
    }

    /// Folders the server writes in without creating them itself each time. A fresh install has none.
    ///
    /// Only under a player's folder that exists: an unplugged disk must not be made anew on the system's.
    pub fn create_folders(&self) -> std::io::Result<()> {
        std::fs::metadata(&self.0.data)?;
        for folder in [self.config(), self.themes(), self.covers(), self.overlays(), self.logs()] {
            std::fs::create_dir_all(folder)?;
        }
        Ok(())
    }
}

/// `root/name`, only when it exists inside `root` once every link is followed.
pub fn existing_inside(root: &Path, name: &str) -> Option<PathBuf> {
    if files::names_another_place(name) {
        return None;
    }
    let parts = Path::new(name).components();
    if parts.clone().any(|part| !matches!(part, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let found = root.join(name).canonicalize().ok()?;
    found.starts_with(root.canonicalize().ok()?).then_some(found)
}

/// That path, or the bare last component: never the path a request spelled.
pub fn inside_or_name(root: &Path, name: &str) -> PathBuf {
    existing_inside(root, name).unwrap_or_else(|| PathBuf::from(text::base_name(name)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn paths(data: &Path) -> Paths {
        let state = PathBuf::from("/state");
        Paths::new(Roots {
            root: "/program".into(),
            data: data.to_owned(),
            state,
            home: "/home/player".into(),
        })
    }

    // spec 01 R25, R26
    #[test]
    fn the_player_s_folders_follow_the_data_root_and_the_program_s_do_not() {
        let paths = paths(Path::new("/userdata"));
        assert_eq!(paths.covers(), Path::new("/userdata/emu/covers"));
        assert_eq!(paths.per_game(), Path::new("/userdata/config/per-game"));
        assert_eq!(paths.shipped_packs(), Path::new("/program/catalog"));
        assert_eq!(paths.interface(), Path::new("/program/frontend/dist"));
    }

    // spec 01 R27
    #[test]
    fn a_relative_rom_folder_follows_the_data_root() {
        let paths = paths(Path::new("/userdata"));
        assert_eq!(paths.resolve_data_path("emu/nes/").unwrap(), Path::new("/userdata/emu/nes/"));
        assert_eq!(paths.resolve_data_path("/mnt/roms").unwrap(), Path::new("/mnt/roms"));
        assert_eq!(paths.resolve_data_path("  "), None);
    }

    // spec 01 R37
    #[test]
    fn a_name_that_is_another_place_opens_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let roms = folder.path().join("nes");
        fs::create_dir(&roms).unwrap();
        fs::write(roms.join("Zelda.nes"), b"").unwrap();
        fs::write(folder.path().join("secret"), b"").unwrap();
        platform::files::link_dir(&roms.join("out"), folder.path()).unwrap();

        assert!(existing_inside(&roms, "Zelda.nes").is_some());
        for name in ["../secret", "out/secret", "/etc/hostname", "missing.nes", "a/../../secret"] {
            assert_eq!(existing_inside(&roms, name), None, "{name}");
        }
        assert_eq!(inside_or_name(&roms, "../secret"), Path::new("secret"));
    }

    #[test]
    fn a_missing_data_folder_is_not_made_anew() {
        let folder = tempfile::tempdir().unwrap();
        let unplugged = folder.path().join("unplugged");
        assert!(paths(&unplugged).create_folders().is_err());
        assert!(!unplugged.exists());
        paths(folder.path()).create_folders().unwrap();
        assert!(folder.path().join("config/themes").is_dir());
    }
}
