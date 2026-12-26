//! The settings RPCS3 itself recommends for a game, given to those it leaves without.
//!
//! RPCS3 has a list of them, `GuiConfigs/config_database.dat`, and applies it as it starts a game, unless the
//! game has settings of its own: it then leaves the whole recommendation out. So every game the player set up
//! by hand loses it, and every game GameCore has a preset for. It is merged in those files, key by key, before
//! the start. A game without a file is left alone: making one would stop RPCS3 from doing it.
//!
//! Never over a value of the player. RPCS3 saves every setting of a game, so one that is there says nothing:
//! it is the player's when it is neither that of `config.yml` nor what GameCore wrote.

use std::{collections::BTreeMap, fs, path::Path};

use platform::files;
use serde_json::{Value, json};

use super::settings_text::{Key, Values, values, with};
use crate::{
    foundation::{errors::Result, worker::Deadline},
    profiles::settings_text::read_file,
};

/// What GameCore wrote, by game: `{"Video/Write Color Buffers": "true"}`.
type Written = BTreeMap<String, String>;

pub struct Files<'a> {
    /// The settings of this game.
    pub custom: &'a Path,
    /// Those of every game, `config.yml`.
    pub base: &'a Path,
    pub database: &'a Path,
    /// What was written, for every game.
    pub memory: &'a Path,
    /// The same as the last Linux edition kept it. Read, never written.
    pub former_memory: &'a Path,
}

/// Merges the recommendation in the file RPCS3 is about to read. Gives the sentence for the screen.
pub fn merge(files: &Files<'_>, serial: &str, deadline: &Deadline) -> Result<Option<String>> {
    let mut memory = match read_json(files.memory).filter(Value::is_object) {
        Some(memory) => memory,
        // Its games are in it: nobody writes over it before the player saw it.
        None if files.memory.exists() => {
            let aside = files.memory.with_extension("json.damaged");
            log::warn!("rpcs3: {} cannot be read, now {}", files.memory.display(), aside.display());
            deadline.commit(|| files::replace_file(files.memory, &aside)).transpose()?;
            json!({})
        }
        None => json!({}),
    };
    let Some(text) = read_file(files.custom)? else {
        // The player took it away: one he makes later is his from the start.
        if memory.as_object_mut().is_some_and(|games| games.remove(serial).is_some()) {
            remember(files.memory, &memory, deadline)?;
        }
        return Ok(None);
    };
    let wanted = recommended(files.database, serial);
    if wanted.is_empty() {
        return Ok(None);
    }
    let odd = |path: &Path| anyhow::anyhow!("{} is not as RPCS3 writes it", path.display());
    let current = values(&text).ok_or_else(|| odd(files.custom))?;
    let base = match read_file(files.base)? {
        Some(text) => values(&text).ok_or_else(|| odd(files.base))?,
        None => Values::new(),
    };
    let mut ours = match memory.get(serial) {
        Some(written) => serde_json::from_value(written.clone()).unwrap_or_default(),
        None => formerly_written(files.former_memory, files.custom),
    };
    let (writes, kept) = plan(&current, &base, &ours, &wanted);
    if !writes.is_empty() {
        let new = writes.iter().fold(text.clone(), |text, (key, value)| with(&text, key, value));
        let mut expected = current;
        expected.extend(writes.clone());
        if values(&new) != Some(expected) {
            return Err(odd(files.custom).into());
        }
        ours.extend(writes.iter().map(|(key, value)| (key.join("/"), value.clone())));
        if let Some(games) = memory.as_object_mut() {
            games.insert(serial.to_owned(), json!(ours));
        }
        let written = deadline.commit(|| {
            let copy = files.custom.with_extension("yml.bak-smart");
            if !copy.exists() {
                files::write_atomically(&copy, text.as_bytes())?;
            }
            // First: cut between the two, GameCore must not take its own value for the player's.
            files::write_atomically(files.memory, &serde_json::to_vec_pretty(&memory)?)?;
            Ok::<_, anyhow::Error>(files::write_atomically(files.custom, new.as_bytes())?)
        });
        if written.transpose()?.is_none() {
            return Ok(None);
        }
    }
    Ok(notice(writes.len(), &kept))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&files::read_shared(path).ok()?).ok()
}

fn remember(path: &Path, memory: &Value, deadline: &Deadline) -> Result<()> {
    let text = serde_json::to_vec_pretty(memory).map_err(anyhow::Error::from)?;
    deadline.commit(|| files::write_atomically(path, &text)).transpose()?;
    Ok(())
}

/// Empty: RPCS3 recommends nothing for this game, or its list is not there. A list in it ("Libraries
/// Control") cannot be merged, and is left out.
fn recommended(database: &Path, serial: &str) -> Values {
    let of_game = |database: &Value| database.get("games")?.get(serial)?.get("config")?.as_str().map(values);
    match read_json(database).as_ref().and_then(of_game) {
        Some(Some(found)) => found,
        Some(None) => {
            log::warn!("rpcs3: what it recommends for {serial} cannot be read");
            Values::new()
        }
        None => Values::new(),
    }
}

/// `~/.local/share/gamecore/rpcs3-smart/owned.json`: folder of RPCS3, game, key, and what was written.
fn formerly_written(memory: &Path, custom: &Path) -> Written {
    let memory = read_json(memory).unwrap_or_default();
    let games = memory.get("config").and_then(Value::as_object).into_iter().flat_map(serde_json::Map::values);
    let is_this = |game: &&Value| {
        game.get("file").and_then(Value::as_str).is_some_and(|file| Path::new(file) == custom)
    };
    let game = games.filter_map(Value::as_object).flat_map(serde_json::Map::values).find(is_this);
    let keys = game.and_then(|game| game.get("keys")).and_then(Value::as_object);
    let written =
        |(key, about): (&String, &Value)| Some((key.clone(), about.get("written")?.as_str()?.to_owned()));
    keys.into_iter().flatten().filter_map(written).collect()
}

/// `True` is `true` to RPCS3.
fn is_same(a: &str, b: &str) -> bool {
    a == b || (a.eq_ignore_ascii_case(b) && ["true", "false"].contains(&a.to_ascii_lowercase().as_str()))
}

/// What to write, and what the player decided otherwise.
fn plan(current: &Values, base: &Values, ours: &Written, wanted: &Values) -> (Values, Vec<Key>) {
    let (mut writes, mut kept) = (Values::new(), Vec::new());
    for (key, value) in wanted {
        let inherited = base.get(key);
        let is_written = match current.get(key) {
            None => inherited.is_none_or(|inherited| !is_same(inherited, value)),
            Some(current) if is_same(current, value) => false,
            // Nobody chose it when it is still what GameCore wrote, or what `config.yml` says.
            Some(current) => {
                let is_nobody_s =
                    ours.get(&key.join("/")).or(inherited).is_some_and(|known| is_same(known, current));
                if !is_nobody_s {
                    kept.push(key.clone());
                }
                is_nobody_s
            }
        };
        if is_written {
            writes.insert(key.clone(), value.clone());
        }
    }
    (writes, kept)
}

fn notice(count: usize, kept: &[Key]) -> Option<String> {
    let mut parts = Vec::new();
    if count > 0 {
        parts.push(format!("{count} recommended setting{} applied", if count > 1 { "s" } else { "" }));
    }
    if !kept.is_empty() {
        let names: Vec<&str> = kept.iter().take(3).filter_map(|key| Some(key.last()?.as_str())).collect();
        let more = if kept.len() > 3 { " …" } else { "" };
        parts.push(format!("kept your value for {}{more} (RPCS3 recommends otherwise)", names.join(", ")));
    }
    (!parts.is_empty()).then(|| format!("RPCS3: {}", parts.join("; ")))
}

/// The folder of a file that may be the first in it.
pub fn make_folder_of(file: &Path) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use super::*;

    const SERIAL: &str = "BCES00509";
    const BASE: &str = "Core:\n  SPU Block Size: Safe\nVideo:\n  Frame limit: PS3 Native\n  Write Color Buffers: false\n  \
                        Vulkan:\n    Adapter: \"\"\n    Asynchronous Texture Streaming: false\nAudio:\n  Renderer: Cubeb\n";
    const OFFICIAL: &str = "Core:\n  Libraries Control:\n    - libvdec.sprx:lle\nVideo:\n  Write Color Buffers: true\n  \
                            Frame limit: 60\n  Vulkan:\n    Asynchronous Texture Streaming: true\n";

    /// What the window of RPCS3 saves for a game: everything, with one choice in it, and a key an older
    /// version left.
    fn custom() -> String {
        BASE.replace("PS3 Native", "30").replace("Audio:", "  Legacy Key: 7\nAudio:")
    }

    struct Pc(tempfile::TempDir);

    impl Pc {
        fn new() -> Self {
            let pc = Self(tempfile::tempdir().unwrap());
            pc.write("base", BASE);
            pc.write("custom", &custom());
            pc.official(OFFICIAL);
            pc
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn write(&self, name: &str, text: &str) {
            files::write_atomically(&self.path(name), text.as_bytes()).unwrap();
        }

        fn custom(&self) -> String {
            fs::read_to_string(self.path("custom")).unwrap()
        }

        fn official(&self, config: &str) {
            self.write("database", &json!({"games": {SERIAL: {"config": config}}}).to_string());
        }

        fn try_launch(&self, limit: u64) -> Result<Option<String>> {
            let [custom, base, database, memory, former_memory] =
                ["custom", "base", "database", "memory.json", "former"].map(|name| self.path(name));
            let files = Files {
                custom: &custom,
                base: &base,
                database: &database,
                memory: &memory,
                former_memory: &former_memory,
            };
            merge(&files, SERIAL, &Deadline::after(Duration::from_secs(limit)))
        }

        fn launch(&self) -> String {
            self.try_launch(60).unwrap().unwrap_or_default()
        }
    }

    #[test]
    fn only_what_nobody_chose_is_written_and_no_other_line_moves() {
        let pc = Pc::new();
        assert_eq!(pc.try_launch(0).unwrap(), None);
        assert_eq!(pc.custom(), custom(), "the game has started");

        let notice = pc.launch();
        let expected = custom()
            .replace("Write Color Buffers: false", "Write Color Buffers: true")
            .replace("Streaming: false", "Streaming: true");
        assert_eq!(pc.custom(), expected);
        assert!(notice.contains("2 recommended settings applied"), "{notice}");
        assert!(notice.contains("kept your value for Frame limit"), "{notice}");
        assert_eq!(fs::read_to_string(pc.path("custom.yml.bak-smart")).unwrap(), custom());
        assert!(!pc.launch().contains("applied"));
        assert_eq!(pc.custom(), expected);
    }

    /// Back to the value of `config.yml`, it looks as if nobody had chosen it: only the memory tells.
    #[test]
    fn a_value_the_player_puts_back_stays() {
        let pc = Pc::new();
        pc.launch();
        pc.write("custom", &pc.custom().replace("Buffers: true", "Buffers: false"));
        assert!(pc.launch().contains("Frame limit, Write Color Buffers (RPCS3"));
        assert!(pc.custom().contains("Write Color Buffers: false"));
    }

    #[test]
    fn a_new_recommendation_replaces_ours_and_that_of_the_last_linux_edition() {
        let pc = Pc::new();
        pc.launch();
        pc.official("Core:\n  SPU Block Size: Mega\nVideo:\n  Write Color Buffers: false");
        pc.launch();
        assert!(pc.custom().contains("SPU Block Size: Mega") && pc.custom().contains("Color Buffers: false"));

        let pc = Pc::new();
        let keys = json!({"Video/Frame limit": {"written": "30", "restore": null, "at": 1}});
        let games = json!({SERIAL: {"file": pc.path("custom"), "created": false, "keys": keys}});
        pc.write("former", &json!({"version": 1, "config": {"/x/rpcs3": games}}).to_string());
        assert!(!pc.launch().contains("kept"));
        assert!(pc.custom().contains("Frame limit: 60"));
    }

    #[test]
    fn a_memory_that_cannot_be_read_is_put_aside_and_not_written_over() {
        let pc = Pc::new();
        pc.write("memory.json", "{half");
        assert!(pc.launch().contains("applied"));
        assert_eq!(fs::read_to_string(pc.path("memory.json.damaged")).unwrap(), "{half");
        assert!(fs::read_to_string(pc.path("memory.json")).unwrap().contains(SERIAL));
    }

    /// A key newer than `config.yml`: a choice or not, nothing says which.
    #[test]
    fn a_value_nobody_can_judge_is_kept() {
        let pc = Pc::new();
        pc.write("base", &BASE.replace("  Write Color Buffers: false\n", ""));
        assert!(pc.launch().contains("Write Color Buffers"));
        assert!(pc.custom().contains("Write Color Buffers: false"));
    }

    #[test]
    fn a_game_without_settings_is_left_to_rpcs3_and_new_ones_are_the_player_s() {
        let pc = Pc::new();
        pc.launch();
        fs::remove_file(pc.path("custom")).unwrap();
        assert_eq!(pc.launch(), "");
        assert!(!pc.path("custom").exists());
        pc.write("custom", &custom());
        assert!(pc.launch().contains("2 recommended settings applied"));
    }

    #[test]
    fn a_file_of_another_form_is_not_touched() {
        let pc = Pc::new();
        let odd = "Video: {Frame limit: 30, Write Color Buffers: false}\n";
        pc.write("custom", odd);
        assert!(pc.try_launch(60).is_err());
        assert_eq!(pc.custom(), odd);
    }
}
