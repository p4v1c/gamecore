//! The folder of the games: a volume of its own on btrfs, so that a restored snapshot of the system does not
//! take the saves back in time, and the player's when somebody else's account made it.

use std::{fs, os::unix::fs::MetadataExt, path::Path};

use anyhow::Result;

use super::{account, pc::Pc};
use crate::{
    record::Record,
    settings::Settings,
    system::{Say, Step},
};

pub struct DataVolume(pub Pc);

impl DataVolume {
    /// The nearest folder above that exists.
    fn is_on_btrfs(&self, folder: &Path) -> bool {
        let Some(present) = folder.ancestors().skip(1).find(|above| above.is_dir()) else { return false };
        // `btrfs` makes one level only.
        Some(present) == folder.parent()
            && self
                .0
                .ask("stat", &["-f", "-c", "%T", "--", &present.to_string_lossy()])
                .is_ok_and(|answer| answer.stdout.trim() == "btrfs")
            && self.0.has("btrfs")
    }

    /// Whether the player cannot write in a folder that is there already.
    fn is_of_another(&self, settings: &Settings) -> Result<bool> {
        let Ok(found) = fs::symlink_metadata(&settings.data) else { return Ok(false) };
        // With the program in it, it is root's, and the folders of the player inside are not.
        if settings.data == settings.root || found.uid() != 0 {
            return Ok(false);
        }
        Ok(account::find(&self.0, &settings.player)?.is_some())
    }
}

impl Step for DataVolume {
    fn name(&self) -> &'static str {
        "data-volume"
    }

    fn label(&self) -> &'static str {
        "Place for the games"
    }

    /// Never undone: it holds the games.
    fn is_recorded(&self, _record: &Record) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let folder = settings.data.display();
        if !settings.data.exists() && settings.data != settings.root && self.is_on_btrfs(&settings.data) {
            return Ok(vec![format!("make {folder} a volume of its own (btrfs)")]);
        }
        let is_of_another = self.is_of_another(settings)?;
        Ok(if is_of_another { vec![format!("give {folder} to {}", settings.player)] } else { vec![] })
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, _say: Say) -> Result<()> {
        if !settings.data.exists() {
            self.0.must("btrfs", &["subvolume", "create", &settings.data.to_string_lossy()])?;
        }
        self.0.system.give_to_player(settings, &settings.data)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{pc, quiet, settings, settings_with};

    #[test]
    fn the_games_get_a_volume_on_btrfs_and_a_plain_folder_elsewhere() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let step = DataVolume(pc.clone());
        let settings = settings(folder.path());
        assert!(step.plan(&settings, &record).unwrap().is_empty());
        super::super::written::write(&pc.file("/usr/bin/btrfs"), b"", 0o755).unwrap();
        fake.behave(|pc| pc.answers.push(("stat -f".into(), "btrfs\n".into())));
        assert_eq!(step.plan(&settings, &record).unwrap().len(), 1);
        step.apply(&settings, &mut record, &quiet).unwrap();
        let asked = fake.asked();
        assert!(asked.contains(&format!("/usr/bin/btrfs subvolume create {}", settings.data.display())));
        assert_eq!(asked.last().unwrap(), &format!("give {}", settings.data.display()));
        // Two levels are missing: a folder like any other.
        let deep = folder.path().join("a/b").to_string_lossy().into_owned();
        let deep = settings_with(folder.path(), &[("GAMECORE_DATA", &deep)]);
        assert!(step.plan(&deep, &record).unwrap().is_empty());
    }
}
