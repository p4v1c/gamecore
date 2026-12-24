//! What the wizard shows as addons, before anything is installed.

use std::path::Path;

use platform::Os;
use serde::Serialize;

use super::repository::Repository;
use crate::system::Say;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offered {
    pub name: String,
    pub label: String,
    pub description: String,
    /// Ticked on a PC that never had GameCore.
    pub default: bool,
}

/// Name, label, what it does. Shown when the repository cannot be reached.
const KNOWN: [(&str, &str, &str); 4] = [
    ("bios-manager", "BIOS", "Drop BIOS files and keys, each filed for its emulator"),
    ("rom-manager", "ROMs", "Upload ROMs from the browser"),
    ("rpcs3-manager", "RPCS3", "Configure PS3 games remotely"),
    ("save-manager", "Saves", "Back up, restore and transfer emulator saves"),
];

/// Fetched in `folder`. The words, when there are any, say why it is the list everybody knows.
pub fn offered(os: Os, folder: &Path, say: Say) -> (Vec<Offered>, Option<String>) {
    let repository = Repository::at(os, folder.to_owned());
    match repository.ensure(say) {
        Ok(()) => (in_repository(&repository), None),
        Err(error) => {
            let known = KNOWN.map(|(name, label, description)| Offered {
                name: name.to_owned(),
                label: label.to_owned(),
                description: description.to_owned(),
                default: name == "rom-manager",
            });
            (
                known.into(),
                Some(format!("The addons repository cannot be reached ({:#}).", error.root_cause())),
            )
        }
    }
}

/// One that cannot be read is left out, not the whole list. The names come from the network and end in a
/// command: one that the install would refuse is not shown.
fn in_repository(repository: &Repository) -> Vec<Offered> {
    let read = |(path, manifest): (std::path::PathBuf, anyhow::Result<serde_json::Map<_, _>>)| {
        let manifest = manifest.ok()?;
        let text = |key: &str| manifest.get(key).and_then(serde_json::Value::as_str).unwrap_or_default();
        let name = path.parent()?.file_name()?.to_str().filter(|name| platform::is_addon_name(name))?;
        Some(Offered {
            name: name.to_owned(),
            label: Some(text("label")).filter(|label| !label.is_empty()).unwrap_or(name).to_owned(),
            description: text("description").to_owned(),
            default: manifest.get("default").and_then(serde_json::Value::as_bool).unwrap_or(false),
        })
    };
    repository.manifests().into_iter().filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    // spec 11 R116
    #[test]
    fn a_name_the_install_would_refuse_is_never_offered() {
        let folder = tempfile::tempdir().unwrap();
        for (name, manifest) in [
            ("rom-manager", r#"{"name": "rom-manager", "label": "ROMs", "default": true}"#),
            ("plain", "{}"),
            ("_template", "{}"),
            ("Bad Name", "{}"),
            ("a.b", "{}"),
            ("torn", "{ torn"),
        ] {
            let addon = folder.path().join("addons").join(name);
            fs::create_dir_all(&addon).unwrap();
            fs::write(addon.join("addon.json"), manifest).unwrap();
        }
        let (found, warning) = offered(Os::Linux, folder.path(), &|_| {});
        let shown: Vec<_> = found.iter().map(|addon| (addon.label.as_str(), addon.default)).collect();
        assert_eq!((shown, warning), (vec![("plain", false), ("ROMs", true)], None));
        assert!(KNOWN.iter().all(|(name, ..)| platform::is_addon_name(name)));
    }
}
