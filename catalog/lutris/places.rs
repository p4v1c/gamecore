//! Where the Flatpak of Lutris keeps its things, as Lutris 0.5.22 and 0.5.23 decide it. Nothing is made here:
//! a `config/lutris` of ours would move all its settings.

use std::path::{Path, PathBuf};

use crate::{
    packs::SettingsFormat,
    profiles::settings_text::{Entry, read_file},
};

pub struct Places {
    home: PathBuf,
    /// `data/lutris` of the Flatpak.
    pub data: PathBuf,
    /// `config/lutris` when it exists, else the same.
    pub config: PathBuf,
}

impl Places {
    pub fn of(home: &Path, app_id: &str) -> Self {
        let root = home.join(".var/app").join(app_id);
        let data = root.join("data/lutris");
        let old = root.join("config/lutris");
        Self { home: home.to_owned(), config: if old.is_dir() { old } else { data.clone() }, data }
    }

    /// A folder the player chose in Lutris.
    fn chosen(&self, key: &str) -> Option<PathBuf> {
        let text = read_file(&self.config.join("lutris.conf")).ok()??;
        let entry = Entry { format: SettingsFormat::Ini, section: Some("lutris"), key };
        let path = entry.read(&text)?.trim().to_owned();
        match path.strip_prefix("~/") {
            Some(rest) => Some(self.home.join(rest)),
            None => (!path.is_empty()).then(|| path.into()),
        }
    }

    /// Every build of Wine, those of Proton too.
    pub fn wine(&self) -> PathBuf {
        self.chosen("runner_dir").unwrap_or_else(|| self.data.join("runners")).join("wine")
    }

    pub fn library(&self) -> PathBuf {
        self.chosen("pga_path").unwrap_or_else(|| self.data.join("pga.db"))
    }

    pub fn cover(&self, slug: &str) -> PathBuf {
        self.data.join("coverart").join(format!("{slug}.jpg"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_folders_are_those_lutris_uses() {
        let home = tempfile::tempdir().unwrap();
        let of = || Places::of(home.path(), "net.lutris.Lutris");
        let root = home.path().join(".var/app/net.lutris.Lutris");
        assert_eq!(of().config, root.join("data/lutris"));
        assert_eq!(of().library(), root.join("data/lutris/pga.db"));
        fs::create_dir_all(root.join("config/lutris")).unwrap();
        fs::write(
            root.join("config/lutris/lutris.conf"),
            "[lutris]\nrunner_dir = ~/runners\npga_path = /x/p.db\n",
        )
        .unwrap();
        assert_eq!(of().config, root.join("config/lutris"));
        assert_eq!(of().wine(), home.path().join("runners/wine"));
        assert_eq!(of().library(), Path::new("/x/p.db"));
    }
}
