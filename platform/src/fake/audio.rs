//! A TV and a headset.

use std::sync::{Arc, Mutex};

use super::controls::{Controls, lock};
use crate::{Audio, AudioLevel, AudioOutput, Error, Os, Result};

const OUTPUTS: [(&str, &str); 2] = [("49", "Living Room TV (HDMI)"), ("52", "Invented Headset")];

struct State {
    level: AudioLevel,
    chosen: String,
}

pub struct FakeAudio {
    controls: Arc<Controls>,
    state: Mutex<State>,
}

impl FakeAudio {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let level = AudioLevel { percent: 40, muted: false };
        Self { controls: controls.clone(), state: Mutex::new(State { level, chosen: "49".to_owned() }) }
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
}
