//! The pads of RetroArch: `input_player<n>_...` lines, put before the first `#include`. Text to text.
//! Spec 07 §1.8, §1.16.
//!
//! RetroArch opens a pad through SDL's GameController as soon as SDL has a mapping for it, and GameCore gives
//! it the same mapping file as to its own reader. The numbers are then those of SDL's names, the same for
//! every pad.

use std::collections::BTreeMap;

use platform::{Os, PadInfo, SdlPad, SdlVersion};
use regex::Regex;

use super::{Answer, Launch, Pad, PadCode, Settings};
use crate::{controllers::ConnectedPad, foundation::errors::Result};

/// `"strategy": "retroarch"`: the file of `controllers.target` is what a console adds to `retroarch.cfg`.
pub struct RetroArch;

impl PadCode for RetroArch {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        // The lines are those of a mapped pad; any other would get buttons that do something else.
        if !pad.has_mapping()? {
            return Ok(Answer::Skipped(format!("nobody knows the buttons of {}", pad.pad.label)));
        }
        settings.change(&settings.target()?, |text| set_up(text, pad.player))?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        settings.change(&settings.target()?, |text| with_block(text, pad.player, block))?;
        Ok(Some(Answer::Done))
    }

    fn can_release(&self) -> bool {
        true
    }

    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        settings.change(&settings.target()?, |text| without(text, player)).map(drop)
    }

    fn renumber(&self, settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
        // On Linux every SDL gives them in the order they came, which is the one of the players.
        if settings.system() != Os::Windows {
            return Ok(());
        }
        // The order only matters between two, and asking makes a press wait.
        let listed = if launch.pads.len() > 1 { launch.list(SdlVersion::Sdl2) } else { None };
        let order = match listed.filter(|pads| !pads.is_empty()) {
            Some(pads) => pads.iter().map(Numbered::of).collect(),
            None => usual_order(launch.pads),
        };
        settings.change(&settings.target()?, |text| renumber(text, &numbers(launch.pads, &order))).map(drop)
    }
}

/// RetroArch's name of a control, what it is, and its number as an SDL GameController. The A of one is the B
/// of the other.
const CONTROLS: [(&str, &str, &str); 16] = [
    ("b", "btn", "0"),
    ("a", "btn", "1"),
    ("y", "btn", "2"),
    ("x", "btn", "3"),
    ("select", "btn", "4"),
    ("start", "btn", "6"),
    ("l", "btn", "9"),
    ("r", "btn", "10"),
    ("l2", "axis", "+4"),
    ("r2", "axis", "+5"),
    ("l3", "btn", "7"),
    ("r3", "btn", "8"),
    ("up", "btn", "11"),
    ("down", "btn", "12"),
    ("left", "btn", "13"),
    ("right", "btn", "14"),
];
const STICKS: [(&str, u8); 4] = [("l_x", 0), ("l_y", 1), ("r_x", 2), ("r_y", 3)];

/// Bytes 14 of a GUID, as text: the driver SDL reads the pad by.
const BY_HIDAPI: &str = "68";
const BY_XINPUT: &str = "78";

/// Player N has SDL's pad N-1; `renumber` corrects it where that is not so.
pub fn set_up(text: &str, player: u8) -> Result<String> {
    set_lines(text, player, &lines(player))
}

fn lines(player: u8) -> String {
    let mut lines = vec![format!("input_player{player}_joypad_index = \"{}\"", player.saturating_sub(1))];
    for (name, kind, number) in CONTROLS {
        lines.push(format!("input_player{player}_{name}_{kind} = \"{number}\""));
    }
    for (name, axis) in STICKS {
        lines.push(format!("input_player{player}_{name}_plus_axis = \"+{axis}\""));
        lines.push(format!("input_player{player}_{name}_minus_axis = \"-{axis}\""));
    }
    lines.join("\n")
}

/// The lines of one player that are GameCore's.
fn owned(player: u8) -> Result<Regex> {
    Ok(Regex::new(&format!(
        r"(?m)^input_player{player}_(?:joypad_index|(?:b|a|y|x|select|start|l|r|l2|r2|l3|r3|up|down|left|right)_(?:btn|axis)|(?:l|r)_(?:x|y)_(?:plus|minus)_axis)\s*=.*(?:\n|$)"
    ))?)
}

pub fn without(text: &str, player: u8) -> Result<String> {
    Ok(owned(player)?.replace_all(text, "").into_owned())
}

/// The lines of this player, written as player 1's. Empty: he has none.
pub fn block_of(text: &str, player: u8) -> Result<String> {
    let lines: String = owned(player)?.find_iter(text).map(|line| line.as_str()).collect();
    retarget(&lines, player, 1)
}

/// Gives this player the lines of player 1 that `block` holds. Any other line of it is left out.
pub fn with_block(text: &str, player: u8, block: &str) -> Result<String> {
    set_lines(text, player, &retarget(&block_of(block, 1)?, 1, player)?)
}

fn retarget(block: &str, from: u8, to: u8) -> Result<String> {
    let named = Regex::new(&format!("(?m)^input_player{from}_"))?;
    let block = named.replace_all(block, format!("input_player{to}_"));
    renumber(&block, &BTreeMap::from([(to, usize::from(to.saturating_sub(1)))]))
}

/// Replaces the lines of this player. RetroArch keeps the first value it reads, so they stand before what
/// the file includes.
fn set_lines(text: &str, player: u8, block: &str) -> Result<String> {
    let base = without(text, player)?;
    let block = block.trim_end();
    if block.is_empty() {
        return Ok(base);
    }
    let include =
        Regex::new(r"(?m)^\s*#include\s+.+$")?.find(&base).map(|found| base.split_at(found.start()));
    let (before, after) = include.unwrap_or((&base, ""));
    let mut new = before.trim_end().to_owned();
    if !new.is_empty() {
        new += "\n\n";
    }
    new += block;
    new += "\n";
    if include.is_some() {
        new += "\n";
        new += after.trim_start_matches('\n');
    }
    Ok(new)
}

/// Points each of these players at a pad by its number. A player without lines stays without.
pub fn renumber(text: &str, numbers: &BTreeMap<u8, usize>) -> Result<String> {
    let mut text = text.to_owned();
    for (player, number) in numbers {
        let index = Regex::new(&format!(r"(?m)^(input_player{player}_joypad_index[^\S\n]*=).*$"))?;
        text = index.replace_all(&text, format!("${{1}} \"{number}\"")).into_owned();
    }
    Ok(text)
}

/// One pad in RetroArch's own list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Numbered {
    pub address: Option<String>,
    /// `None`: an Xbox pad, which an old SDL cannot tell from another.
    pub model: Option<(u16, u16)>,
}

impl Numbered {
    pub fn of(pad: &SdlPad) -> Self {
        if pad.guid.get(28..30) == Some(BY_XINPUT) {
            return Self::default();
        }
        Self { address: pad.address.clone(), model: Some((pad.vendor, pad.product)) }
    }
}

/// The order of RetroArch's SDL when it was not asked: by driver, its own one for Sony and Nintendo first,
/// then XInput by slot, then the others.
pub fn usual_order(pads: &[ConnectedPad]) -> Vec<Numbered> {
    let mut pads: Vec<&ConnectedPad> = pads.iter().collect();
    pads.sort_by_key(|pad| {
        let driver = match pad.device.guid.get(28..30) {
            Some(BY_HIDAPI) => 0,
            Some(BY_XINPUT) => 1,
            _ => 2,
        };
        (driver, pad.device.xinput_slot)
    });
    let numbered = |pad: &ConnectedPad| Numbered {
        address: pad.device.address.clone(),
        model: Some((pad.device.vendor, pad.device.product)),
    };
    pads.into_iter().map(numbered).collect()
}

/// The number of each player's pad in `order`: by address, then by model, then what is left, which is the
/// Xbox pads in the order of their slots.
pub fn numbers(pads: &[ConnectedPad], order: &[Numbered]) -> BTreeMap<u8, usize> {
    let mut players: Vec<(u8, &PadInfo)> =
        pads.iter().filter_map(|pad| Some((pad.player?, &pad.device))).collect();
    players.sort_by_key(|(_, pad)| pad.xinput_slot);
    let mut free: Vec<(usize, &Numbered)> = order.iter().enumerate().collect();
    let mut numbers = BTreeMap::new();
    let ways: [fn(&PadInfo, &Numbered) -> bool; 3] = [
        |pad, other| pad.address.is_some() && pad.address == other.address,
        |pad, other| Some((pad.vendor, pad.product)) == other.model,
        |_, _| true,
    ];
    for is_same in ways {
        for (player, pad) in &players {
            if numbers.contains_key(player) {
                continue;
            }
            if let Some(at) = free.iter().position(|(_, other)| is_same(pad, other)) {
                numbers.insert(*player, free.remove(at).0);
            }
        }
    }
    numbers
}
