//! PCSX2 and DuckStation. Their packs only name the kind of pad and the multitap.
//!
//! Both bind by the name of a button, never by the pad: what a player needs is a section with his number, a
//! pad that has sticks, and from the third on the multitap. Without it both leave `[Pad3]` out of the game.

use std::sync::LazyLock;

use platform::{Os, SdlVersion};
use regex::Regex;

use super::{
    super::{Pack, ini, pack::Multitap},
    Answer, Launch, Pad, PadCode, Settings,
};
use crate::{controllers::ConnectedPad, foundation::errors::Result};

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let (file, player, pack) = (settings.target()?, pad.player, settings.pack);
        let mut answer = Answer::Done;
        settings.change(&file, |text| {
            let first = ini::body(text, "Pad1").filter(|first| names_a_pad(first));
            let Some(first) = first else {
                let why = format!("[Pad1] names no pad to copy: player {player} is left alone");
                answer = Answer::Skipped(why);
                return Ok(text.to_owned());
            };
            let header = format!("Pad{player}");
            let is_usable =
                |body: &&str| names_a_pad(body) && !body.lines().any(|line| line.trim_end() == "Type = None");
            let mut new = match ini::body(text, &header).filter(is_usable) {
                Some(_) => text.to_owned(),
                None => ini::set_body(text, &header, &with_number(first, usize::from(player) - 1)),
            };
            if let Some(kind) = pad_type(pack) {
                new = ini::set_keys(&new, &header, &[("Type", kind)]).unwrap_or(new);
            }
            if let Some(tap) = multitap(pack).filter(|tap| player >= tap.from_player) {
                new = ini::set_keys(&new, &tap.section, &[(&tap.key, &tap.value)]).unwrap_or(new);
            }
            Ok(new)
        })?;
        Ok(answer)
    }

    fn can_release(&self) -> bool {
        true
    }

    /// A section without its pad drives nothing. The multitap is an accessory that some games refuse: it
    /// leaves with the last player who needs it.
    fn release(&self, settings: &mut Settings<'_>, _player: u8, occupied: &[u8]) -> Result<()> {
        let (file, pack) = (settings.target()?, settings.pack);
        let Some(tap) = multitap(pack) else { return Ok(()) };
        if occupied.iter().any(|player| *player >= tap.from_player) {
            return Ok(());
        }
        settings
            .change(&file, |text| {
                let new = ini::set_keys(text, &tap.section, &[(&tap.key, &tap.off_value)]);
                Ok(new.unwrap_or_else(|| text.to_owned()))
            })
            .map(drop)
    }

    /// On Windows an Xbox pad has the number of its XInput slot, and keeps it when another one leaves; the
    /// others get what is left.
    fn renumber(&self, settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
        if settings.system() != Os::Windows || launch.pads.iter().all(|pad| pad.player.is_none()) {
            return Ok(());
        }
        let listed = launch.list(SdlVersion::Sdl3).unwrap_or_default();
        let mut numbered: Vec<Numbered> = listed
            .iter()
            .filter_map(|pad| {
                Some(Numbered {
                    number: pad.number?.into(),
                    model: (pad.vendor, pad.product),
                    address: pad.address.clone(),
                    path: pad.path.clone(),
                })
            })
            .collect();
        if numbered.is_empty() {
            numbered = usual_numbers(launch.pads);
        }
        let numbers = numbers(launch.pads, numbered);
        let last = settings.pack.controllers.as_ref().map_or(0, |pads| pads.max_players);
        let file = settings.target()?;
        settings.change(&file, |text| Ok(renumbered(text, last, &numbers))).map(drop)
    }
}

fn number() -> Option<&'static Regex> {
    static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\bSDL-\d+/").ok());
    NUMBER.as_ref()
}

fn names_a_pad(body: &str) -> bool {
    number().is_some_and(|number| number.is_match(body))
}

fn with_number(body: &str, new: usize) -> String {
    match number() {
        Some(number) => number.replace_all(body, format!("SDL-{new}/")).into_owned(),
        None => body.to_owned(),
    }
}

fn pad_type(pack: &Pack) -> Option<&str> {
    pack.controllers.as_ref()?.pad_type.as_deref()
}

fn multitap(pack: &Pack) -> Option<&Multitap> {
    pack.controllers.as_ref()?.multitap.as_ref()
}

/// One pad, as the SDL of the emulator numbers it.
struct Numbered {
    number: usize,
    model: (u16, u16),
    address: Option<String>,
    path: String,
}

/// By the rule of SDL, when the emulator's own could not be asked.
/// ponytail: a pad that stayed while another left may keep a higher number than this gives.
fn usual_numbers(pads: &[ConnectedPad]) -> Vec<Numbered> {
    let slots: Vec<usize> = pads.iter().filter_map(|pad| pad.device.xinput_slot).map(usize::from).collect();
    let mut free = (0..).filter(|number| !slots.contains(number));
    let numbered = |pad: &ConnectedPad| {
        Some(Numbered {
            number: pad.device.xinput_slot.map(usize::from).or_else(|| free.next())?,
            model: (pad.device.vendor, pad.device.product),
            address: pad.device.address.clone(),
            path: pad.device.path.clone(),
        })
    };
    pads.iter().filter_map(numbered).collect()
}

type IsSame<'a> = &'a dyn Fn(&ConnectedPad, &Numbered) -> bool;

/// Each player with the number of his pad: the pad itself, then the one of that model in its XInput slot,
/// then one of that model, then what is left.
fn numbers(pads: &[ConnectedPad], mut free: Vec<Numbered>) -> Vec<(u8, usize)> {
    let mut players: Vec<(u8, &ConnectedPad)> =
        pads.iter().filter_map(|pad| Some((pad.player?, pad))).collect();
    players.sort_by_key(|(player, _)| *player);
    free.sort_by_key(|pad| pad.number);
    let is_model =
        |pad: &ConnectedPad, other: &Numbered| (pad.device.vendor, pad.device.product) == other.model;
    let ways: [IsSame<'_>; 4] = [
        &|pad, other| {
            let is_address = pad.device.address.is_some() && pad.device.address == other.address;
            is_address || (!other.path.is_empty() && pad.device.path == other.path)
        },
        &|pad, other| is_model(pad, other) && pad.device.xinput_slot.map(usize::from) == Some(other.number),
        &is_model,
        &|_, _| true,
    ];
    let mut numbers: Vec<(u8, usize)> = Vec::new();
    for is_same in ways {
        for (player, pad) in &players {
            if numbers.iter().any(|(known, _)| known == player) {
                continue;
            }
            if let Some(at) = free.iter().position(|other| is_same(pad, other)) {
                numbers.push((*player, free.remove(at).number));
            }
        }
    }
    numbers
}

/// A player without a pad gets a number nobody has, or he would mirror another one.
fn renumbered(text: &str, last: u8, numbers: &[(u8, usize)]) -> String {
    let mut spare = (0..).filter(|number| !numbers.iter().any(|(_, used)| used == number));
    let mut text = text.to_owned();
    for player in 1..=last {
        let header = format!("Pad{player}");
        let Some(body) = ini::body(&text, &header).filter(|body| names_a_pad(body)) else { continue };
        let known = numbers.iter().find(|(known, _)| *known == player).map(|(_, number)| *number);
        let Some(number) = known.or_else(|| spare.next()) else { continue };
        text = ini::set_body(&text, &header, &with_number(body, number));
    }
    text
}

#[cfg(test)]
mod tests {
    use platform::PadInfo;
    use serde_json::{Value, json};

    use super::{
        super::{
            super::{Tile, launch_plan, launcher_here, testing::id},
            renumber,
            scenarios::{DS4, DUALSENSE, LONG, Played, Step, replay},
        },
        *,
    };
    use crate::{emulators::testing::pretend_installed, foundation::worker::Deadline};

    const PACKS: [&str; 2] = ["pcsx2", "duckstation"];

    #[test]
    fn the_recorded_scenarios_give_the_bytes_of_the_present_editions() {
        PACKS.into_iter().for_each(replay);
    }

    /// A pad of a test: its model, its address when SDL can tell it, its slot when it is an Xbox one.
    type Known = ((u16, u16), Option<&'static str>, Option<u8>);
    const XBOX: Known = ((0x045e, 0x0b13), None, Some(0));
    const XBOX_2: Known = ((0x045e, 0x0b13), None, Some(1));
    const OLD_XBOX: Known = ((0x045e, 0x028e), None, None);
    const SENSE: Known = ((0x054c, 0x0ce6), Some("40:1b:5f:00:00:01"), None);
    const SENSE_2: Known = ((0x054c, 0x0ce6), Some("40:1b:5f:00:00:02"), None);

    struct Pc(Played, String);

    impl Pc {
        fn on(pack: &str, system: Os) -> Self {
            let played = Played::on(pack, system);
            pretend_installed(&played.server.app, &id(pack));
            let file = played.pack.controllers.as_ref().unwrap().target[0].clone();
            Self(played, file)
        }

        /// A launch with these players in order, while the emulator's own SDL gives those numbers.
        fn launch(&self, players: &[Known], listed: &[(u8, Known)]) {
            let (server, pack) = (&self.0.server, &self.0.pack);
            let pads: Vec<Value> = listed
                .iter()
                .map(|(number, ((vendor, product), address, _))| {
                    json!({"vendor": vendor, "product": product, "guid": "", "name": "", "path": "",
                        "address": address, "axes": 6, "mapping": "", "number": number})
                })
                .collect();
            server.pc().happen("sdl-answers", &json!({"version": "sdl3", "pads": pads})).unwrap();
            let first = server.app.machine.pad_reader.pads().remove(0);
            let connected = |(player, (model, address, slot)): (u8, &Known)| ConnectedPad {
                player: Some(player),
                ..ConnectedPad::new(PadInfo {
                    vendor: model.0,
                    product: model.1,
                    address: address.map(str::to_owned),
                    xinput_slot: *slot,
                    path: String::new(),
                    ..first.clone()
                })
            };
            let pads: Vec<_> = (1..).zip(players).map(connected).collect();
            let tile = Tile::of_pack(pack, launcher_here(&server.app, pack));
            let plan = launch_plan(&server.app, &tile, Some("/games/a.iso".as_ref())).unwrap();
            renumber(&server.app, &plan, &pads, &Deadline::after(LONG)).unwrap();
        }

        /// The number each player's section names, from player 1.
        fn numbers(&self) -> Vec<usize> {
            let text = self.0.text(&self.1);
            let sections = (1..=4).filter_map(|player| ini::body(&text, &format!("Pad{player}")));
            let named = sections.filter(|body| names_a_pad(body)).map(|body| {
                let number = number().unwrap();
                let named: Vec<_> = number.find_iter(body).map(|found| found.as_str()).collect();
                assert!(named.iter().all(|name| *name == named[0]), "a section names one pad");
                named[0].trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap()
            });
            named.collect()
        }
    }

    #[test]
    fn on_windows_each_player_gets_the_number_of_his_own_pad() {
        for pack in PACKS {
            let pc = Pc::on(pack, Os::Windows);
            // The one that stayed: player 2, who has no pad, must not mirror player 1.
            pc.launch(&[XBOX_2], &[(1, XBOX_2)]);
            assert_eq!(pc.numbers(), [1, 0], "{pack}");
            pc.launch(&[SENSE, XBOX], &[(0, XBOX), (1, SENSE)]);
            assert_eq!(pc.numbers(), [1, 0], "{pack}");
            // On slot 0 again, and second here.
            pc.launch(&[XBOX, XBOX_2], &[(0, XBOX), (1, XBOX_2)]);
            assert_eq!(pc.numbers(), [0, 1], "{pack}");
            pc.launch(&[XBOX_2, XBOX], &[(0, XBOX), (1, XBOX_2)]);
            assert_eq!(pc.numbers(), [1, 0], "{pack}");
            pc.launch(&[SENSE, SENSE_2], &[(0, SENSE_2), (1, SENSE)]);
            assert_eq!(pc.numbers(), [1, 0], "{pack}");
            pc.launch(&[OLD_XBOX, XBOX_2], &[(0, ((0x045e, 0x02ff), None, None)), (1, XBOX_2)]);
            assert_eq!(pc.numbers(), [0, 1], "{pack}: other ids take what is left");
            // The emulator's SDL does not answer.
            pc.launch(&[XBOX_2, SENSE], &[]);
            assert_eq!(pc.numbers(), [1, 0], "{pack}");

            let before = pc.0.text(&pc.1);
            pc.launch(&[], &[(1, XBOX_2)]);
            assert_eq!(pc.0.text(&pc.1), before, "{pack}: nobody plays");
        }
    }

    #[test]
    fn a_third_player_joins_after_the_numbers_moved() {
        for pack in PACKS {
            let mut pc = Pc::on(pack, Os::Windows);
            pc.launch(&[XBOX_2], &[(1, XBOX_2)]);
            pc.0.step(&Step::Set(3, &DS4, 0));
            pc.launch(&[SENSE, XBOX, XBOX_2], &[(0, XBOX), (1, XBOX_2), (2, SENSE)]);
            assert_eq!(pc.numbers(), [2, 0, 1], "{pack}");
        }
    }

    #[test]
    fn on_linux_the_numbers_are_those_of_the_players() {
        let pc = Pc::on("pcsx2", Os::Linux);
        pc.launch(&[XBOX_2], &[(1, XBOX_2)]);
        assert_eq!(pc.numbers(), [0, 1]);
    }

    #[test]
    fn a_first_player_without_a_pad_is_not_copied() {
        let mut pc = Pc::on("pcsx2", Os::Linux);
        let text = pc.0.text(&pc.1).replace("SDL-0/", "Keyboard/");
        let folder = crate::packs::config_folder(&pc.0.server.app, &pc.0.pack).unwrap();
        platform::files::write_atomically(&folder.join(&pc.1), text.as_bytes()).unwrap();
        let said = pc.0.step(&Step::Set(3, &DUALSENSE, 0));
        assert!(said[0].contains("names no pad to copy"), "{said:?}");
        assert_eq!(pc.0.text(&pc.1), text);
    }
}
