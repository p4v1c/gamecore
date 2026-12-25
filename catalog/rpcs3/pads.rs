//! RPCS3 finds a pad by its name, `Device: <name> <number>`, the number counting from 1 the pads of that
//! name, whoever plays with them. A name that is nearly right is a dead pad, and only its log says so.

use std::{ops::Range, sync::LazyLock};

use regex::Regex;

use crate::{
    foundation::errors::Result,
    packs::pads::{Answer, Pad, PadCode, Settings},
};

const PLAYERS: Range<u8> = 1..8;

#[expect(clippy::unwrap_used, reason = "a constant that a test runs")]
static DEVICE: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?m)^(  Device: ).*$").unwrap());
#[expect(clippy::unwrap_used, reason = "a constant that a test runs")]
static BINDING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s+(?:Cross|Circle|Square|Triangle|Start):[ \t]*(\S+)").unwrap());

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let (target, player) = (settings.target()?, pad.player);
        let Some(text) = settings.read(&target)? else { return Ok(Answer::Done) };
        let Some(name) = &pad.pad.sdl_name else {
            return Ok(Answer::Skipped(format!(
                "nobody knows the name RPCS3 gives to {} — Player {player} left as it was",
                pad.pad.label
            )));
        };
        let Some(place) = block(text, player) else {
            return Ok(Answer::Skipped(format!("its settings have no Player {player}")));
        };
        // RPCS3 empties the whole player when it does not find his pad. The buttons go by the part they
        // play, the same for every pad: those of another player are right.
        let is_whole = |place: &Range<usize>| text.get(place.clone()).is_some_and(is_bound);
        let others = PLAYERS.filter(|other| *other != player).filter_map(|other| block(text, other));
        let Some(source) = [place.clone()].into_iter().chain(others).find(is_whole) else {
            return Ok(Answer::Skipped(format!(
                "Player {player} has no button, and no other player to take them from"
            )));
        };
        let device = format!("{name} {}", pad.pad.twin + 1);
        let new = with_device(text, place, source, &device);
        settings.write(&target, new)?;
        Ok(Answer::Done)
    }

    fn can_release(&self) -> bool {
        true
    }

    /// The first settings have that same empty name. The buttons stay, for the next pad.
    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        let target = settings.target()?;
        settings.change(&target, |text| {
            Ok(match block(text, player) {
                Some(place) => with_device(text, place.clone(), place, "\"\""),
                None => text.to_owned(),
            })
        })?;
        Ok(())
    }
}

/// What follows `Player N Input:`, up to the next one.
fn block(text: &str, player: u8) -> Option<Range<usize>> {
    let title = format!("Player {player} Input:\n");
    let starts = text.match_indices(&title).map(|(at, _)| at);
    let mut starts = starts.filter(|at| *at == 0 || text.as_bytes().get(at - 1) == Some(&b'\n'));
    let start = starts.next()? + title.len();
    let length = text.get(start..)?.find("\nPlayer ").map(|end| end + 1);
    Some(start..length.map_or(text.len(), |length| start + length))
}

/// Whether it would drive a pad.
fn is_bound(block: &str) -> bool {
    block.contains("Handler: SDL")
        && BINDING
            .captures_iter(block)
            .any(|found| found.get(1).is_some_and(|key| !key.as_str().starts_with("\"\"")))
}

/// `text` with, at `place`, the player who is at `source`, his pad called `device`.
fn with_device(text: &str, place: Range<usize>, source: Range<usize>, device: &str) -> String {
    let part = |range: Range<usize>| text.get(range).unwrap_or_default();
    // A name is any text: `$1` in it is no group.
    let new = DEVICE.replace(part(source), |line: &regex::Captures<'_>| format!("{}{device}", &line[1]));
    [part(0..place.start), &new, part(place.end..text.len())].concat()
}

#[cfg(test)]
mod tests {
    use platform::Os;

    use crate::packs::pads::scenarios::{DS4, Played, Step, UNKNOWN, replay};

    #[test]
    fn the_recorded_scenarios() {
        replay("rpcs3");
    }

    #[test]
    fn a_pad_nobody_can_name_changes_nothing() {
        let mut pc = Played::on("rpcs3", Os::Linux);
        let said = pc.step(&Step::Set(1, &UNKNOWN, 0));
        assert!(said[0].contains("nobody knows the name"), "{said:?}");
    }

    /// RPCS3 leaves a player so when it does not find his pad: it was never repaired.
    #[test]
    fn a_player_without_buttons_takes_those_of_another() {
        let mut pc = Played::on("rpcs3", Os::Linux);
        let name = "input_configs/global/Default.yml";
        let path = crate::packs::config_folder(&pc.server.app, &pc.pack).unwrap().join(name);
        let null = pc.text(name).replace("Handler: SDL", "Handler: \"Null\"");
        platform::files::write_atomically(&path, null.as_bytes()).unwrap();
        let said = pc.step(&Step::Set(2, &DS4, 0));
        assert!(said[0].contains("no other player"), "{said:?}");
        assert_eq!(pc.text(name), null);
    }
}
