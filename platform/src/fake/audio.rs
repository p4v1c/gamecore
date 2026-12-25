//! A TV and a headset, and what plays: `POST /api/dev/plays`, with the `sound_id` of a program GameCore starts, or
//! on Windows its `process`. The same `name` again replaces it; `{"name": "...", "stops": true}` ends it.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::controls::{Controls, lock};
use crate::{Audio, AudioLevel, AudioOutput, Error, LevelChange, Os, Result, SoundStream};

const OUTPUTS: [(&str, &str); 2] = [("49", "Living Room TV (HDMI)"), ("52", "Invented Headset")];

struct State {
    level: AudioLevel,
    chosen: String,
}

pub struct FakeAudio {
    controls: Arc<Controls>,
    state: Mutex<State>,
    streams: Arc<Mutex<Vec<SoundStream>>>,
}

impl FakeAudio {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let level = AudioLevel { percent: 40, muted: false };
        let state = Mutex::new(State { level, chosen: "49".to_owned() });
        let streams: Arc<Mutex<Vec<SoundStream>>> = Arc::default();
        let playing = streams.clone();
        controls.on("plays", json!({"name": "Invented Radio", "sound_id": null}), move |body| {
            let text = |key: &str| body[key].as_str().map(str::to_owned);
            let name = text("name").ok_or_else(|| Error::other("name: which program?"))?;
            let mut playing = lock(&playing);
            playing.retain(|stream| stream.name != name);
            if body["stops"] != true {
                playing.push(SoundStream {
                    id: name.clone(),
                    sound_id: text("sound_id"),
                    process: body["process"].as_u64().and_then(|pid| u32::try_from(pid).ok()),
                    name,
                    is_playing: body["is_silent"] != true,
                    level: AudioLevel {
                        percent: body["percent"].as_u64().map_or(100, |percent| percent.min(100) as u8),
                        muted: body["muted"] == true,
                    },
                });
            }
            Ok(())
        });
        Self { controls: controls.clone(), state, streams }
    }
}

impl Audio for FakeAudio {
    fn level(&self) -> Result<AudioLevel> {
        self.controls.check("audio")?;
        Ok(lock(&self.state).level)
    }

    fn outputs(&self) -> Result<Vec<AudioOutput>> {
        self.controls.check("audio")?;
        let chosen = lock(&self.state).chosen.clone();
        let output = |(id, name): (&str, &str)| AudioOutput {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default: id == chosen,
        };
        Ok(OUTPUTS.into_iter().map(output).collect())
    }

    fn set_volume(&self, percent: u8) -> Result<()> {
        self.controls.act("audio", format!("volume {percent}"))?;
        let level = &mut lock(&self.state).level;
        level.percent = percent;
        level.muted &= percent == 0;
        Ok(())
    }

    fn choose_output(&self, id: &str) -> Result<()> {
        self.controls.act("audio", format!("output {id}"))?;
        if !OUTPUTS.iter().any(|(known, _)| *known == id) {
            return Err(Error::other(match self.controls.system {
                Os::Linux => format!("Object '{id}' not found"),
                Os::Windows => "There is no such output.".to_owned(),
            }));
        }
        lock(&self.state).chosen = id.to_owned();
        Ok(())
    }

    fn keeps_levels(&self) -> bool {
        self.controls.system == Os::Linux
    }

    fn streams(&self) -> Result<Vec<SoundStream>> {
        self.controls.check("audio")?;
        Ok(lock(&self.streams).clone())
    }

    fn set_stream(&self, id: &str, change: LevelChange) -> Result<()> {
        self.controls.act("audio", format!("{id}: {:?} {:?}", change.percent, change.muted))?;
        // One program alone may refuse too: it is ending.
        self.controls.check(id)?;
        let mut streams = lock(&self.streams);
        let stream = streams.iter_mut().find(|stream| stream.id == id).ok_or(Error::Unavailable)?;
        stream.level.percent = change.percent.unwrap_or(stream.level.percent);
        stream.level.muted = change.muted.unwrap_or(stream.level.muted);
        Ok(())
    }
}
