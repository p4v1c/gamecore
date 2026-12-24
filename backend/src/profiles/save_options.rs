//! Options of an emulator that name its folder of saves: the value of who plays goes over them, and the
//! owner's own comes back. Spec 04 §1.5 "keys".
//!
//! The owner's values are in `.primary.json`, written before the emulator's file changes: a power cut
//! between the two leaves something to give back. The file and the option are its key, not the pack: gb, gbc
//! and gba share one file, and what the start of one kept is what the start of another gives back. The
//! Python edition reads and writes the same file.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use platform::{crash_point, files};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::settings_text::{Entry, read_file, write_file};
use crate::{
    foundation::{
        errors::Result,
        json_store::{JsonStore, Loaded},
    },
    packs::SettingsFormat,
};

/// What was written where. `None`: the option was absent.
pub type OwnValues = BTreeMap<String, Option<String>>;

/// One option GameCore writes for the saves, with what is needed to undo it when its pack is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveOption {
    pub file: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub key: String,
    /// Written when the option is absent: its emulator would not write it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

impl SaveOption {
    fn entry(&self) -> Entry<'_> {
        Entry { format: SettingsFormat::Ini, section: self.section.as_deref(), key: &self.key }
    }

    /// The spelling is the one of the files on the players' disks.
    fn id(&self) -> String {
        format!("key:{}:{}:{}", self.file.display(), self.section.as_deref().unwrap_or_default(), self.key)
    }
}

/// What a store of the folder of saves holds. A broken file is put aside and counts as empty; one that
/// cannot be read is an error, or the next write would forget where the owner's saves are.
pub fn known<T>(store: &JsonStore<T>) -> Result<Arc<T>>
where
    T: Serialize + DeserializeOwned + Default + Clone,
{
    if !store.path().parent().is_some_and(Path::exists) {
        // Nobody but the first profile ever played.
        return Ok(Arc::default());
    }
    match store.load() {
        Loaded::Missing | Loaded::Good(_) => {}
        Loaded::Unreadable(_) => store.change(|_| Ok(()))?,
    }
    Ok(store.read())
}

/// Writes the values of who plays. `None`: only the default of that option matters.
pub fn place(store: &JsonStore<OwnValues>, options: &[(SaveOption, Option<String>)]) -> Result<()> {
    for (file, options) in by_file(options, |(option, _)| option) {
        // A file nobody wrote yet: the emulator takes its own values for everything else.
        let text = read_file(file)?.unwrap_or_default();
        let mut own = OwnValues::new();
        let mut changed = text.clone();
        let known = known(store)?;
        for (option, value) in &options {
            if let Some(value) = value {
                let id = option.id();
                if !known.contains_key(&id) {
                    let found = option.entry().read(&text);
                    own.insert(id, found.filter(|found| !is_of_a_profile(store, found)));
                }
                changed = option.entry().write(&changed, Some(value));
            }
        }
        let changed = with_defaults(changed, options.iter().map(|(option, _)| option));
        if !own.is_empty() {
            store.change(|values| {
                values.extend(own);
                Ok(())
            })?;
            crash_point("saves:own values kept");
        }
        if changed != text {
            write_file(file, &changed)?;
            crash_point("saves:options written");
        }
    }
    Ok(())
}

/// Puts the owner's values back, then forgets them. A file that is gone has nothing to give back.
pub fn give_back(store: &JsonStore<OwnValues>, options: &[SaveOption]) -> Result<()> {
    for (file, options) in by_file(options, |option| option) {
        let Some(text) = read_file(file)? else { continue };
        let known = known(store)?;
        let mut changed = text.clone();
        for option in &options {
            if let Some(own) = known.get(&option.id()) {
                changed = option.entry().write(&changed, own.as_deref());
            } else if option.entry().read(&changed).is_some_and(|found| is_of_a_profile(store, &found)) {
                changed = option.entry().write(&changed, None);
            }
        }
        let changed = with_defaults(changed, options.iter().copied());
        if changed != text {
            write_file(file, &changed)?;
            crash_point("saves:options back");
        }
        if options.iter().any(|option| known.contains_key(&option.id())) {
            store.change(|values| {
                for option in &options {
                    values.remove(&option.id());
                }
                Ok(())
            })?;
            crash_point("saves:own values forgotten");
        }
    }
    Ok(())
}

/// A folder of the profiles is never the owner's choice: `.primary.json` was lost, or this is melonDS after
/// the Python edition, which remembers nothing for it.
fn is_of_a_profile(store: &JsonStore<OwnValues>, value: &str) -> bool {
    store.path().parent().is_some_and(|root| {
        leads_into(value, &files::path_for_emulator(root)) || leads_into(value, &root.to_string_lossy())
    })
}

/// Bare, quoted, or with the escapes of JSON and TOML, which the Windows edition in Python writes.
fn leads_into(value: &str, root: &str) -> bool {
    let value = value.trim();
    let bare = || value.trim_matches(['"', '\'']).to_owned();
    let value = serde_json::from_str(value).unwrap_or_else(|_| bare());
    let plain = |path: &str| files::path_identity(Path::new(path)).replace('\\', "/");
    plain(&value).strip_prefix(&plain(root)).is_some_and(|rest| rest.starts_with('/'))
}

fn by_file<T>(rows: &[T], option: impl Fn(&T) -> &SaveOption) -> BTreeMap<&Path, Vec<&T>> {
    let mut files: BTreeMap<&Path, Vec<&T>> = BTreeMap::new();
    for row in rows {
        files.entry(&option(row).file).or_default().push(row);
    }
    files
}

fn with_defaults<'a>(text: String, options: impl Iterator<Item = &'a SaveOption>) -> String {
    options.fold(text, |text, option| match &option.default {
        Some(default) if option.entry().read(&text).is_none() => option.entry().write(&text, Some(default)),
        _ => text,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    struct Emulator {
        folder: TempDir,
        store: JsonStore<OwnValues>,
    }

    impl Emulator {
        fn with(text: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            fs::create_dir(folder.path().join("saves")).unwrap();
            fs::write(folder.path().join("emu.ini"), text).unwrap();
            let store = JsonStore::new(folder.path().join("saves/.primary.json"), |_| {});
            Self { folder, store }
        }

        fn option(&self, section: Option<&str>, key: &str) -> SaveOption {
            let file = self.folder.path().join("emu.ini");
            SaveOption { file, section: section.map(str::to_owned), key: key.to_owned(), default: None }
        }

        fn text(&self) -> String {
            fs::read_to_string(self.folder.path().join("emu.ini")).unwrap()
        }

        fn place(&self, option: &SaveOption, value: &str) -> Result<()> {
            place(&self.store, &[(option.clone(), Some(value.to_owned()))])
        }

        fn give_back(&self, option: &SaveOption) -> Result<()> {
            give_back(&self.store, std::slice::from_ref(option))
        }
    }

    // spec 04 R35
    #[test]
    fn the_owner_s_value_comes_back_after_two_others_played() {
        let before = "[Folders]\nBios = bios\nMemoryCards = /mnt/cards\n\n[UI]\nx = 1\n";
        let emulator = Emulator::with(before);
        let cards = emulator.option(Some("Folders"), "MemoryCards");
        for who in ["sam", "ana"] {
            emulator.place(&cards, who).unwrap();
            assert_eq!(emulator.text(), before.replace("/mnt/cards", who));
        }
        emulator.give_back(&cards).unwrap();
        assert_eq!(emulator.text(), before);
        assert!(emulator.store.read().is_empty());
        emulator.give_back(&cards).unwrap();
        assert_eq!(emulator.text(), before);
    }

    // spec 04 R35
    #[test]
    fn an_option_that_was_not_there_is_not_there_again() {
        let emulator = Emulator::with("[Main]\nVersion = 3\n");
        let cards = emulator.option(Some("MemoryCards"), "Directory");
        emulator.place(&cards, "/sam").unwrap();
        assert!(emulator.text().contains("[MemoryCards]\nDirectory = /sam\n"));
        emulator.give_back(&cards).unwrap();
        assert!(!emulator.text().contains("Directory"));

        // No file at all: the first profile writes none, another one gets his folder.
        fs::remove_file(&cards.file).unwrap();
        emulator.give_back(&cards).unwrap();
        assert!(!cards.file.exists());
        emulator.place(&cards, "/sam").unwrap();
        assert_eq!(emulator.text(), "[MemoryCards]\nDirectory = /sam\n");
    }

    // spec 04 R35
    #[test]
    fn values_kept_by_the_present_edition_are_given_back() {
        let emulator = Emulator::with("saves = \"/sam\"\nstates = \"/sam\"\n");
        let (saves, states) = (emulator.option(None, "saves"), emulator.option(None, "states"));
        // As Python's json writes it.
        let file = serde_json::json!(saves.file).to_string();
        let file = file.trim_matches('"');
        let kept =
            format!("{{\n  \"key:{file}::saves\": \"\\\"/é\\\"\",\n  \"key:{file}::states\": null\n}}");
        fs::write(emulator.store.path(), kept).unwrap();
        give_back(&emulator.store, &[saves, states]).unwrap();
        assert_eq!(emulator.text(), "saves = \"/é\"\n");
    }

    #[test]
    fn a_folder_of_a_profile_is_never_taken_for_the_owner_s() {
        let left = |emulator: &Emulator| {
            let folder = files::path_for_emulator(&emulator.folder.path().join("saves/b2/melonds"));
            fs::write(emulator.folder.path().join("emu.ini"), format!("[Instance0]\nPath = \"{folder}\"\n"))
        };
        let emulator = Emulator::with("");
        let path = emulator.option(Some("Instance0"), "Path");
        left(&emulator).unwrap();
        emulator.give_back(&path).unwrap();
        assert_eq!(emulator.text(), "[Instance0]\n");
        left(&emulator).unwrap();
        emulator.place(&path, "\"/ana\"").unwrap();
        emulator.give_back(&path).unwrap();
        assert_eq!(emulator.text(), "[Instance0]\n");
    }

    // spec 04 R35; the Windows edition writes melonDS's folder with JSON's escapes
    #[test]
    fn a_folder_of_a_profile_is_known_however_it_is_spelled() {
        let root = r"C:\Users\p\GameCore\emu\profile-saves";
        for value in [
            r#""C:\\Users\\p\\GameCore\\emu\\profile-saves\\b2\\melonds""#,
            r#""C:/Users/p/GameCore/emu/profile-saves/b2/melonds""#,
            r"'C:\Users\p\GameCore\emu\profile-saves\b2\melonds'",
            r"C:\Users\p\GameCore\emu\profile-saves\b2\pcsx2",
        ] {
            assert!(leads_into(value, root), "{value}");
        }
        for value in [r#""""#, "", r#""D:\\saves""#, r#""C:/Users/p/GameCore/emu/profile-saves-mine/x""#] {
            assert!(!leads_into(value, root), "{value}");
        }
    }

    // spec 04 R39
    #[test]
    fn a_default_is_written_when_the_emulator_would_not_write_it_again() {
        let emulator = Emulator::with("[Core]\n");
        let path = SaveOption { default: Some("\"/own\"".into()), ..emulator.option(Some("Core"), "Path") };
        let version = SaveOption { default: Some("1.01".into()), ..emulator.option(Some("Core"), "Version") };
        place(&emulator.store, &[(path.clone(), Some("\"/sam\"".into())), (version.clone(), None)]).unwrap();
        assert_eq!(emulator.text(), "[Core]\nPath = \"/sam\"\nVersion = 1.01\n");
        give_back(&emulator.store, &[path, version]).unwrap();
        assert_eq!(emulator.text(), "[Core]\nVersion = 1.01\nPath = \"/own\"\n");
    }

    // spec 04 R38
    #[test]
    fn values_that_cannot_be_read_stop_the_launch() {
        let emulator = Emulator::with("saves = mine\n");
        // What a program that holds the file does, on every system: it is there and does not open.
        fs::create_dir(emulator.store.path()).unwrap();
        assert!(emulator.place(&emulator.option(None, "saves"), "sam").is_err());
        assert_eq!(emulator.text(), "saves = mine\n");
    }
}
