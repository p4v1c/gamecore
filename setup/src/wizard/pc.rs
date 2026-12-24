//! What the pages are told about this PC.

use std::{
    fs,
    path::{Path, PathBuf},
};

use platform::Os;
use serde::Serialize;
use serde_json::{Value, json};

use super::Wizard;
use crate::{addons, conf::Values, record::Record, release, settings::Settings, steps};

/// As the network knows it.
pub fn name() -> Option<String> {
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        fs::read_to_string("/proc/sys/kernel/hostname").ok()
    };
    name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty())
}

#[derive(Serialize)]
pub struct Folder {
    name: String,
    path: String,
}

impl Wizard {
    /// The choices of the last install, or those of a new one.
    pub fn describe(&self) -> Value {
        let facts = self.system.facts();
        let found = Record::open(&self.system.state_dir()).and_then(|record| {
            let is_again = record.setting("CodeRoot").is_some();
            if !is_again {
                self.system.check_system()?;
            }
            Ok((is_again, Settings::resolve(&Values::new(), &record, &facts)?.0))
        });
        let (is_again, settings) = match found {
            Ok(found) => found,
            Err(error) => return json!({"problem": format!("{error:#}")}),
        };
        let version = release::version_in(&self.shown).ok().flatten();
        let mut settings_shown = settings.clone();
        settings_shown.root.clone_from(&self.shown);
        // Without the list everything or nothing can still be chosen.
        let packs = steps::catalogue(&*self.system, &settings_shown).unwrap_or_default();
        let packs: Vec<_> = packs
            .into_iter()
            .filter(|pack| pack.offered)
            .map(|pack| json!({"id": pack.id, "kind": pack.kind, "label": pack.label}))
            .collect();
        json!({
            "system": release::system_name(facts.os),
            "version": version,
            "is_again": is_again,
            "was_console": self.was_console,
            "proposed": settings.proposed(),
            "has_web_password": settings.has_web_password(),
            "packs": packs,
        })
    }

    pub fn addons(&self) -> Value {
        let os = self.system.facts().os;
        let (offered, warning) = addons::offered(os, &self.work.join("addons"), &|_| {});
        json!({"addons": offered, "warning": warning})
    }

    /// Folders only: a pad has no other way to say where something is. An empty `path` gives where to begin.
    pub fn folders(&self, path: &str) -> Value {
        let path = Path::new(path);
        if !path.is_absolute() {
            return json!({"path": "", "parent": null, "folders": self.places()});
        }
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) => {
                return json!({"path": path, "parent": path.parent().unwrap_or(Path::new("")),
                "folders": [], "problem": format!("This folder cannot be read: {error}")});
            }
        };
        let mut folders: Vec<_> = entries
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with(['.', '$']))
            .filter(|entry| entry.path().is_dir())
            .map(|entry| folder(entry.path()))
            .collect();
        folders.sort_by_key(|folder| folder.name.to_lowercase());
        // Above a disk: the list of the places.
        json!({"path": path, "parent": path.parent().unwrap_or(Path::new("")), "folders": folders})
    }

    /// Where disks and USB sticks show up.
    fn places(&self) -> Vec<Folder> {
        let facts = self.system.facts();
        let places: Vec<PathBuf> = match facts.os {
            Os::Windows => (b'A'..=b'Z').map(|letter| format!("{}:\\", char::from(letter)).into()).collect(),
            Os::Linux => {
                let player = facts.player.unwrap_or_default();
                vec![
                    format!("/run/media/{player}").into(),
                    format!("/home/{player}").into(),
                    "/mnt".into(),
                    "/".into(),
                ]
            }
        };
        places.into_iter().filter(|place| place.is_dir()).map(folder).collect()
    }
}

fn folder(path: PathBuf) -> Folder {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    Folder { name, path: path.to_string_lossy().into_owned() }
}
