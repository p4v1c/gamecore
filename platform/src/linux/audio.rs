//! Linux: PipeWire, asked through `wpctl` and `pw-dump`.

mod streams;

use std::time::Duration;

use super::session;
use crate::{Audio, AudioLevel, AudioOutput, Error, LevelChange, Result, SoundStream, ask};

pub use streams::name_for_sound;

/// `wpctl` answers in some milliseconds, or never when PipeWire is stuck.
const LIMIT: Duration = Duration::from_secs(5);
const DEFAULT: &str = "@DEFAULT_AUDIO_SINK@";

#[derive(Default)]
pub struct LinuxAudio {
    asked: streams::Asked,
}

impl Audio for LinuxAudio {
    fn level(&self) -> Result<AudioLevel> {
        let answer = wpctl(&["get-volume", DEFAULT])?;
        read_level(&answer).ok_or_else(|| Error::other(format!("wpctl get-volume said {answer:?}")))
    }

    fn outputs(&self) -> Result<Vec<AudioOutput>> {
        Ok(read_outputs(&wpctl(&["status"])?))
    }

    fn set_volume(&self, percent: u8) -> Result<()> {
        wpctl(&["set-volume", DEFAULT, &format!("{}%", percent.min(100))])?;
        if percent > 0 {
            wpctl(&["set-mute", DEFAULT, "0"])?;
        }
        Ok(())
    }

    fn choose_output(&self, id: &str) -> Result<()> {
        // Sent by a client: a number and never an option.
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::other(format!("{id:?} is not an output")));
        }
        wpctl(&["set-default", id]).map(|_| ())
    }

    fn keeps_levels(&self) -> bool {
        true
    }

    fn streams(&self) -> Result<Vec<SoundStream>> {
        self.asked.streams()
    }

    fn set_stream(&self, id: &str, change: LevelChange) -> Result<()> {
        self.asked.set(id, change)
    }
}

fn wpctl(args: &[&str]) -> Result<String> {
    run("wpctl", args, LIMIT)
}

fn run(program: &str, args: &[&str], limit: Duration) -> Result<String> {
    let answer = ask(session::command(program).args(args), limit)?;
    if answer.is_success() { Ok(answer.stdout) } else { Err(Error::other(answer.complaint())) }
}

/// `Volume: 0.75`, or `Volume: 0.75 [MUTED]`.
fn read_level(answer: &str) -> Option<AudioLevel> {
    let (_, rest) = answer.split_once("Volume:")?;
    let volume: f64 = rest.split_whitespace().next()?.parse().ok()?;
    let percent = (volume * 100.0).round().clamp(0.0, 100.0) as u8;
    Some(AudioLevel { percent, muted: rest.contains("MUTED") })
}

/// `wpctl status` draws a tree: a bare word opens a family, a branch opens a section of it. Only the `Sinks`
/// of `Audio` count, and any other heading ends them: read otherwise, the microphone is an output too.
fn read_outputs(status: &str) -> Vec<AudioOutput> {
    let mut outputs = Vec::new();
    let mut is_audio = false;
    let mut is_sinks = false;
    for line in status.lines() {
        if line.starts_with(|first: char| first.is_ascii_alphabetic()) {
            (is_audio, is_sinks) = (line.trim() == "Audio", false);
        } else if let Some((_, section)) = line.split_once("├─ ").or_else(|| line.split_once("└─ ")) {
            is_sinks = is_audio && section.trim() == "Sinks:";
        } else if is_sinks {
            outputs.extend(read_output(line));
        }
    }
    outputs
}

/// ` │  *   49. Built-in Audio Analog Stereo  [vol: 0.50]`
fn read_output(line: &str) -> Option<AudioOutput> {
    let (node, _) = line.trim_start_matches([' ', '│']).split_once("[vol:")?;
    let is_default = node.starts_with('*');
    let (id, name) = node.trim_start_matches(['*', ' ']).split_once(". ")?;
    id.parse::<u32>().ok()?;
    Some(AudioOutput { id: id.to_owned(), name: name.trim().to_owned(), is_default })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "PipeWire 'pipewire-0' [1.6.7, user@pc, cookie:1]
 └─ Clients:
        31. WirePlumber                         [1.6.7, user@pc, pid:1]

Audio
 ├─ Devices:
 │      42. Built-in Audio                      [alsa]
 │
 ├─ Sinks:
 │  *   49. Built-in Audio Analog Stereo        [vol: 0.50]
 │      51. TV. Living room                     [vol: 1.00 MUTED]
 │
 ├─ Sources:
 │  *   50. Microphone                          [vol: 1.00]
 │
 └─ Streams:

Video
 ├─ Sinks:
 │  *   60. A camera                            [vol: 1.00]
";

    // spec 08 R70
    #[test]
    fn only_the_sinks_of_audio_are_outputs() {
        let output = |id: &str, name: &str, is_default| AudioOutput {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default,
        };
        let wanted =
            [output("49", "Built-in Audio Analog Stereo", true), output("51", "TV. Living room", false)];
        assert_eq!(read_outputs(STATUS), wanted);
        assert!(read_outputs("").is_empty());
    }

    // spec 08 R70
    #[test]
    fn a_level_is_read_with_its_mute() {
        assert_eq!(read_level("Volume: 0.75\n"), Some(AudioLevel { percent: 75, muted: false }));
        assert_eq!(read_level("Volume: 1.20 [MUTED]\n"), Some(AudioLevel { percent: 100, muted: true }));
        assert_eq!(read_level("Translate ID error"), None);
    }

    #[test]
    fn an_output_that_is_an_option_is_never_passed_on() {
        assert!(LinuxAudio::default().choose_output("--help").is_err());
        assert!(LinuxAudio::default().choose_output("").is_err());
    }
}
