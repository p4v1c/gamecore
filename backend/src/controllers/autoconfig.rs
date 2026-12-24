//! The switch "set my controllers up for me": one for the console, and an exception for each emulator.
//! Spec 06 §1.13.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::foundation::{PackId, errors::Result, json_store::JsonStore, paths::Paths};

/// The file as it is: `{"enabled": true, "packs": {"dolphin": false}}`. Only an exact `false` is off, so that
/// a wrong value never leaves somebody with a dead pad.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Switch(Map<String, Value>);

impl Switch {
    pub fn is_on(&self) -> bool {
        self.0.get("enabled") != Some(&Value::Bool(false))
    }

    /// The exception of this emulator, or the one kept under an id it had before.
    pub fn is_pack_on(&self, id: &PackId, former_ids: &[PackId]) -> bool {
        let packs = self.0.get("packs").and_then(Value::as_object);
        let mut names = std::iter::once(id).chain(former_ids).map(PackId::as_str);
        names.find_map(|name| packs?.get(name)) != Some(&Value::Bool(false))
    }
}

pub fn store(paths: &Paths) -> JsonStore<Switch> {
    JsonStore::new(paths.config_file("controller-autoconfig.json"), |_| {})
}

/// `pack`: the emulator and the ids it had before; `None`: the switch of the console.
pub fn set(store: &JsonStore<Switch>, pack: Option<(&PackId, &[PackId])>, is_on: bool) -> Result<()> {
    store.change(|Switch(file)| {
        let Some((id, former_ids)) = pack else {
            file.insert("enabled".to_owned(), is_on.into());
            return Ok(());
        };
        file.entry("enabled").or_insert(Value::Bool(true));
        let packs = file.entry("packs").or_insert_with(|| json!({}));
        if !packs.is_object() {
            *packs = json!({});
        }
        if let Some(packs) = packs.as_object_mut() {
            // On is the absence of an exception: there is then no `true` that could contradict the console's.
            for former in std::iter::once(id).chain(former_ids) {
                packs.shift_remove(former.as_str());
            }
            if !is_on {
                packs.insert(id.as_str().to_owned(), Value::Bool(false));
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> PackId {
        PackId::parse(text).unwrap()
    }

    fn in_folder(text: Option<&str>) -> (tempfile::TempDir, JsonStore<Switch>) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("controller-autoconfig.json");
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
        }
        (folder, JsonStore::new(path, |_| {}))
    }

    // spec 06 R63
    #[test]
    fn a_broken_or_odd_file_reads_as_on() {
        for text in [None, Some("{\"enab"), Some("[]"), Some("{\"enabled\": 0, \"packs\": [1]}"), Some("{}")]
        {
            let (_folder, store) = in_folder(text);
            let switch = store.read();
            assert!(switch.is_on() && switch.is_pack_on(&id("dolphin"), &[]), "{text:?}");
        }
    }

    /// Written by the present edition.
    #[test]
    fn a_file_of_the_present_edition_is_read() {
        let (_folder, store) =
            in_folder(Some("{\n  \"enabled\": false,\n  \"packs\": {\n    \"dolphin\": false\n  }\n}"));
        let switch = store.read();
        assert!(!switch.is_on());
        assert!(!switch.is_pack_on(&id("dolphin"), &[]));
        assert!(!switch.is_pack_on(&id("gamecube"), &[id("dolphin")]), "its former id");
        assert!(switch.is_pack_on(&id("nes"), &[]));
    }

    // spec 06 R63
    #[test]
    fn an_exception_taken_back_leaves_no_trace() {
        let (_folder, store) = in_folder(None);
        set(&store, Some((&id("nes"), &[])), false).unwrap();
        assert_eq!(
            serde_json::to_value(&*store.read()).unwrap(),
            json!({"enabled": true, "packs": {"nes": false}})
        );
        set(&store, Some((&id("switch"), &[id("nes")])), true).unwrap();
        set(&store, None, false).unwrap();
        assert_eq!(serde_json::to_value(&*store.read()).unwrap(), json!({"enabled": false, "packs": {}}));
    }
}
