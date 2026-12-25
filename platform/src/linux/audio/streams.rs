//! The programs that play. What GameCore starts carries its id in its streams: Discord, the browser and the TV
//! pages are one Electron, and an emulator in a sandbox gives a process number of its own. WirePlumber files
//! the levels it remembers under the same id, so each keeps its own.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use serde_json::Value;

use super::{LIMIT, run, wpctl};
use crate::{AudioLevel, Error, LevelChange, Result, SoundStream, linux::processes::is_stopped};

const TAG: &str = "gamecore.";
/// What a shared screen listens through: `electron/discord/pipewire-sound.js`.
const SHARE: &str = "gamecore-share";
const LONGEST_NAME: usize = 60;
/// `wpctl` waits for a frozen program to confirm, although it has given its order in some milliseconds.
const FROZEN_LIMIT: Duration = Duration::from_millis(500);

/// The environment that names a program to PipeWire, whichever way it plays. The role is there because
/// WirePlumber files a level by role first: SDL plays as "Game", and one level would do for every emulator.
pub fn name_for_sound(id: &str) -> [(&'static str, String); 2] {
    let tag = format!("{TAG}{id}");
    [
        ("PULSE_PROP", format!("application.id={tag}")),
        ("PIPEWIRE_PROPS", format!(r#"{{ application.id = "{tag}" media.role = "{tag}" }}"#)),
    ]
}

/// The levels asked of frozen programs. One that speaks to PipeWire itself applies them, and tells them, only
/// once it runs again.
#[derive(Default)]
pub struct Asked(Mutex<HashMap<String, AudioLevel>>);

impl Asked {
    pub fn streams(&self) -> Result<Vec<SoundStream>> {
        let found = self.read()?;
        Ok(found.into_iter().map(|(stream, _)| stream).collect())
    }

    /// With whether its program is frozen.
    fn read(&self) -> Result<Vec<(SoundStream, bool)>> {
        let mut found = read(&run("pw-dump", &[], LIMIT)?, is_stopped)?;
        let mut asked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        asked.retain(|id, _| found.iter().any(|(stream, is_frozen)| *is_frozen && stream.id == *id));
        for (stream, _) in &mut found {
            stream.level = asked.get(&stream.id).copied().unwrap_or(stream.level);
        }
        Ok(found)
    }

    pub fn set(&self, id: &str, change: LevelChange) -> Result<()> {
        let found = self.read()?;
        let Some((stream, is_frozen)) = found.into_iter().find(|(stream, _)| stream.id == id) else {
            return Err(Error::Unavailable);
        };
        let node = id.split(':').next().unwrap_or_default();
        let order = |words: &[&str]| match is_frozen {
            false => wpctl(words).map(drop),
            true => match run("wpctl", words, FROZEN_LIMIT) {
                Ok(_) | Err(Error::TimedOut) => Ok(()),
                Err(error) => Err(error),
            },
        };
        if let Some(percent) = change.percent {
            order(&["set-volume", node, &format!("{}%", percent.min(100))])?;
        }
        if let Some(muted) = change.muted {
            order(&["set-mute", node, if muted { "1" } else { "0" }])?;
        }
        if is_frozen {
            let percent = change.percent.unwrap_or(stream.level.percent);
            let muted = change.muted.unwrap_or(stream.level.muted);
            let mut asked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            asked.insert(stream.id, AudioLevel { percent, muted });
        }
        Ok(())
    }
}

/// What `pw-dump` prints, and which programs are frozen.
fn read(dump: &str, is_frozen: impl Fn(i32) -> bool) -> Result<Vec<(SoundStream, bool)>> {
    let objects: Vec<Value> =
        serde_json::from_str(dump).map_err(|error| Error::other(format!("pw-dump: {error}")))?;
    // The process that speaks to PipeWire: for a program of PulseAudio its server, which is never frozen.
    let speaker = |node: &Value| {
        let client = node.pointer("/info/props/client.id")?.as_u64()?;
        let client = objects.iter().find(|object| object["id"].as_u64() == Some(client))?;
        i32::try_from(client.pointer("/info/props/pipewire.sec.pid")?.as_i64()?).ok()
    };
    let streams = objects.iter().filter_map(|node| Some((read_stream(node)?, node)));
    Ok(streams.map(|(stream, node)| (stream, speaker(node).is_some_and(&is_frozen))).collect())
}

/// `None`: not a program that plays.
fn read_stream(node: &Value) -> Option<SoundStream> {
    let info = node.get("info")?;
    let props = info.get("props")?;
    let prop = |name: &str| props.get(name).and_then(Value::as_str).unwrap_or_default();
    let is_player = node["type"] == "PipeWire:Interface:Node" && prop("media.class") == "Stream/Output/Audio";
    // A link group is a loopback or a filter: it carries the sound of others.
    let is_plumbing = props.get("node.link-group").is_some() || prop("node.name").starts_with(SHARE);
    if !is_player || is_plumbing {
        return None;
    }
    let sound_id = prop("application.id").strip_prefix(TAG).map(str::to_owned);
    let name = Some(prop("application.name")).filter(|name| !name.is_empty()).unwrap_or(prop("node.name"));
    let name = name.replace(char::is_control, " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(LONGEST_NAME).collect();
    let is_playing = info.get("state")? == "running" && !name.is_empty();
    // Numbers of nodes are given again; the serial is not.
    let id = format!("{}:{}", node["id"].as_u64()?, props.get("object.serial")?.as_u64()?);
    let level = read_level(info.pointer("/params/Props/0").unwrap_or(&Value::Null));
    Some(SoundStream { id, sound_id, process: None, name, is_playing, level })
}

/// The loudest channel, on the scale of `wpctl`, which is the cube root.
fn read_level(props: &Value) -> AudioLevel {
    let channels = props["channelVolumes"].as_array().into_iter().flatten().filter_map(Value::as_f64);
    let loudest = channels.reduce(f64::max).or_else(|| props["volume"].as_f64()).unwrap_or(1.0);
    let percent = (loudest.max(0.0).cbrt() * 100.0).round().clamp(0.0, 100.0) as u8;
    AudioLevel { percent, muted: props["mute"] == true }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn node(id: u64, volume: f64, props: Value) -> Value {
        let mut all =
            json!({"media.class": "Stream/Output/Audio", "object.serial": id + 1000, "client.id": 9});
        all.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
        let level = json!([{"volume": 1.0, "mute": id == 62, "channelVolumes": [volume, 0.0]}]);
        let state = if id == 66 { "idle" } else { "running" };
        json!({"id": id, "type": "PipeWire:Interface:Node",
            "info": {"state": state, "props": all, "params": {"Props": level}}})
    }

    /// A real answer, cut to the fields that are read: a native player, four Electrons of which one is not
    /// ours, Firefox, a loopback, and a shared screen's.
    #[test]
    fn the_same_program_is_told_apart_by_its_id() {
        let found = read(include_str!("pw-dump.json"), |_| false).unwrap();
        let mut found: Vec<_> =
            found.iter().map(|(it, _)| (it.sound_id.as_deref().unwrap_or("-"), it.name.as_str())).collect();
        found.sort_unstable();
        let wanted = [
            ("-", "Chromium"),
            ("browser", "Chromium"),
            ("discord", "Chromium"),
            ("interface", "Chromium"),
            ("snes", "pw-play"),
            ("youtube", "Firefox"),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn only_what_plays_is_a_stream_and_its_level_is_that_of_wpctl() {
        let dump = json!([
            {"id": 0, "type": "PipeWire:Interface:Core", "info": {"props": {}}},
            {"id": 9, "type": "PipeWire:Interface:Client", "info": {"props": {"pipewire.sec.pid": 4242}}},
            {"id": 10, "type": "PipeWire:Interface:Node", "info": null},
            node(60, 0.125, json!({"application.id": "gamecore.snes", "application.name": "snes9x"})),
            node(62, 1.0, json!({"application.id": "gamecore.discord", "client.id": 8})),
            node(65, 8.0, json!({"application.name": "Some\nplayer <b>"})),
            node(66, 1.0, json!({"application.name": "speech-dispatcher-dummy"})),
            node(67, 1.0, json!({"node.name": "gamecore-share-takes"})),
            node(68, 1.0, json!({"node.name": "output.loopback", "node.link-group": "loopback-1"})),
            node(69, 1.0, json!({"media.class": "Stream/Input/Audio", "application.id": "gamecore.discord"})),
        ]);
        let found = read(&dump.to_string(), |pid| pid == 4242).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|(it, frozen)| {
                (it.id.as_str(), it.name.as_str(), it.level.percent, it.level.muted, it.is_playing, *frozen)
            })
            .collect();
        let wanted = [
            ("60:1060", "snes9x", 50, false, true, true),
            ("62:1062", "", 100, true, false, false),
            ("65:1065", "Some player <b>", 100, false, true, true),
            ("66:1066", "speech-dispatcher-dummy", 100, false, false, true),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn an_answer_that_is_no_list_is_an_error_and_not_a_silent_pc() {
        for answer in ["", "not json", "{}"] {
            assert!(read(answer, |_| false).is_err(), "{answer:?}");
        }
        assert_eq!(read("[3, null]", |_| false), Ok(Vec::new()));
    }

    #[test]
    fn a_program_is_named_for_both_ways_of_playing() {
        let wanted = r#"{ application.id = "gamecore.snes" media.role = "gamecore.snes" }"#;
        assert_eq!(name_for_sound("snes").map(|(_, value)| value), ["application.id=gamecore.snes", wanted]);
    }
}
