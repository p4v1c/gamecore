//! The options of Lutris that make games fast, written only where nobody chose. Its own ones are mostly the
//! same, but it finds out from inside its sandbox, and may be wrong there.

use std::{collections::BTreeSet, fs, path::Path};

use crate::{
    foundation::errors::Result,
    packs::SettingsFormat,
    profiles::settings_text::{Entry, read_file, write_file},
};

const RUNNER: [(&str, &str); 4] = [("dxvk", "true"), ("vkd3d", "true"), ("esync", "true"), ("fsync", "true")];

/// `version`: the build of Wine to use, unless the player chose one that is not `ours`.
pub fn write_defaults(
    config: &Path,
    version: Option<&str>,
    ours: &BTreeSet<String>,
    data: &Path,
) -> Result<()> {
    change(&config.join("runners/wine.yml"), "wine", |text| {
        let mut text = RUNNER.iter().fold(text, |text, (key, value)| set_absent(&text, "wine", key, value));
        let entry = entry("wine", "version");
        let present = plain(&entry.read(&text).unwrap_or_default());
        if let Some(version) = version
            && (present.is_empty() || ours.contains(&present))
        {
            text = entry.write(&text, Some(version));
        }
        text
    })?;
    let games = data.join("emu/lutris-games");
    let written = serde_json::to_string(&games.to_string_lossy())?;
    let mut is_used = false;
    change(&config.join("system.yml"), "system", |text| {
        let text = set_absent(&text, "system", "gamemode", "true");
        let text = set_absent(&text, "system", "game_path", &written);
        is_used =
            entry("system", "game_path").read(&text).is_some_and(|path| Path::new(&plain(&path)) == games);
        text
    })?;
    if is_used {
        fs::create_dir_all(games)?;
    }
    Ok(())
}

fn entry<'a>(section: &'a str, key: &'a str) -> Entry<'a> {
    Entry { format: SettingsFormat::Yaml, section: Some(section), key }
}

fn set_absent(text: &str, section: &str, key: &str, value: &str) -> String {
    let entry = entry(section, key);
    if entry.read(text).is_some() { text.to_owned() } else { entry.write(text, Some(value)) }
}

/// A file that is not written as Lutris writes it is left alone: an option added in the wrong place would hide
/// those of the player.
fn change(path: &Path, section: &str, edit: impl FnOnce(String) -> String) -> Result<()> {
    let present = read_file(path)?.unwrap_or_default();
    let Some(text) = open_section(&present, section) else {
        log::warn!("{}: not written the usual way, left alone", path.display());
        return Ok(());
    };
    let changed = edit(text);
    if changed == present { Ok(()) } else { write_file(path, &changed) }
}

/// The text with a section that takes options. Lutris writes an empty one `{}`.
fn open_section(text: &str, section: &str) -> Option<String> {
    if text.trim() == "{}" {
        return Some(String::new());
    }
    let mut open = String::new();
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        let is_plain =
            |name: &str| name.chars().all(|letter| letter.is_alphanumeric() || "_-".contains(letter));
        let is_inside = bare.is_empty() || bare.starts_with([' ', '#', '-']);
        let (name, value) = if is_inside { ("", "") } else { bare.split_once(':')? };
        match value.trim() {
            _ if !is_plain(name) => return None,
            _ if name != section => open.push_str(line),
            "" => open.push_str(line),
            "{}" | "null" => open.push_str(&format!("{section}:\n")),
            _ => return None,
        }
    }
    Some(open)
}

fn plain(value: &str) -> String {
    let value = value.trim();
    if value.starts_with('"') {
        return serde_json::from_str(value).unwrap_or_default();
    }
    value
        .strip_prefix('\'')
        .and_then(|value| value.strip_suffix('\''))
        .map_or_else(|| value.to_owned(), |value| value.replace("''", "'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(wine: Option<&str>, system: Option<&str>, version: Option<&str>) -> (String, String, bool) {
        let folder = tempfile::tempdir().unwrap();
        let (config, data) = (folder.path().join("lutris"), folder.path().join("data"));
        fs::create_dir_all(config.join("runners")).unwrap();
        for (name, text) in [("runners/wine.yml", wine), ("system.yml", system)] {
            if let Some(text) = text {
                fs::write(config.join(name), text).unwrap();
            }
        }
        write_defaults(&config, version, &["GE-Proton9-1".to_owned()].into(), &data).unwrap();
        let read = |name: &str| fs::read_to_string(config.join(name)).unwrap();
        let data_text = data.display().to_string().replace('\\', "/");
        let system = read("system.yml").replace(r"\\", "/").replace(&data_text, "DATA");
        (read("runners/wine.yml"), system, data.join("emu/lutris-games").is_dir())
    }

    #[test]
    fn a_new_lutris_gets_everything() {
        let (wine, system, is_made) = written(None, Some("system: {}\n"), Some("GE-Proton10-1"));
        assert_eq!(
            wine,
            "wine:\n  dxvk: true\n  vkd3d: true\n  esync: true\n  fsync: true\n  version: GE-Proton10-1\n"
        );
        assert_eq!(system, "system:\n  gamemode: true\n  game_path: \"DATA/emu/lutris-games\"\n");
        assert!(is_made);
        assert!(!written(None, None, None).0.contains("version"));
    }

    #[test]
    fn what_the_player_chose_stays() {
        let wine = "wine:\n  dxvk: false\n  esync: true\n  fsync: true\n  version: lutris-7\n  vkd3d: true\n";
        let system = "system:\n  env:\n    A: '1'\n  game_path: /mnt/games\n  gamemode: false\n";
        let found = written(Some(wine), Some(system), Some("GE-Proton10-1"));
        assert_eq!(found, (wine.to_owned(), system.to_owned(), false));
        let followed = wine.replace("lutris-7", "GE-Proton9-1");
        let found = written(Some(&followed), None, Some("GE-Proton10-1"));
        assert_eq!(found.0, wine.replace("lutris-7", "GE-Proton10-1"), "one of ours is followed");
    }

    #[test]
    fn a_file_written_another_way_is_left_alone() {
        for text in ["wine: {dxvk: false}\n", "{wine: {dxvk: false}}\n", "[1, 2]\n"] {
            assert_eq!(written(Some(text), None, Some("GE-Proton10-1")).0, text);
        }
    }
}
