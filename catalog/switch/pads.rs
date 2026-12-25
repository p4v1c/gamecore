//! Ryujinx finds a pad by its GUID, to the letter: a player whose id it does not find has no pad, and no log
//! says so. So the GUID is asked of the emulator's own SDL2 and only its bytes are put in another order. One
//! made from the numbers of the maker and of the model breaks as soon as a pad changes its cable for radio.
//!
//! The number before it counts the pads of one GUID in the order of that SDL2, whoever plays with them.

use std::collections::BTreeMap;

use platform::SdlVersion;
use serde_json::{Map, Value, json};

use crate::{
    controllers::same_pad,
    foundation::errors::Result,
    packs::pads::{Answer, Launch, Pad, PadCode, Settings},
};

const PAD: &str = "GamepadSDL2";
/// Nintendo has A on the right where SDL has it below, and X and Y are as crossed. Bound by place, the button
/// a game names is the one the thumb is on.
const BY_PLACE: [(&str, &str); 4] =
    [("button_a", "B"), ("button_b", "A"), ("button_x", "Y"), ("button_y", "X")];
/// For Nintendo's own pads: SDL calls their buttons by what is printed on them.
const BY_LABEL: [(&str, &str); 4] =
    [("button_a", "A"), ("button_b", "B"), ("button_x", "X"), ("button_y", "Y")];
const NINTENDO: &str = "-057e-";

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let target = settings.target()?;
        let Some(text) = settings.read(&target)? else { return Ok(Answer::Done) };
        let (mut config, player) = (serde_json::from_str::<Value>(text).ok(), pad.player);
        let Some(slots) = config.as_mut().and_then(slots) else {
            return Ok(Answer::Skipped("Config.json is not one of Ryujinx".into()));
        };
        let seen = pad.seen_by(SdlVersion::Sdl2)?;
        let Some(guid) = seen.and_then(|seen| ryujinx_guid(&seen.guid)) else {
            let name = &pad.pad.label;
            return Ok(Answer::Skipped(format!(
                "its SDL2 does not see {name} — Player {player} left as it was"
            )));
        };
        let twin = pad.pad.twin;
        let id = format!("{twin}-{guid}");
        let name = format!("{} ({twin})", pad.pad.sdl_name.as_ref().unwrap_or(&pad.pad.device.name));
        let index = format!("Player{player}");

        // This pad held another place in an older session. Left there, one pad would play for two.
        for slot in slots.iter_mut() {
            if slot["id"] == id && slot["player_index"] != index {
                name_pad(slot, "", "");
            }
        }
        let model = slots.iter().find(|slot| slot["backend"] == PAD).cloned();
        match slots.iter_mut().find(|slot| slot["player_index"] == index) {
            Some(slot) if slot["backend"] == PAD => name_pad(slot, &id, &name),
            place => {
                let Some(mut new) = model else {
                    return Ok(Answer::Skipped(format!(
                        "no pad to copy the buttons from — Player {player} left as it was"
                    )));
                };
                if let Some(new) = new.as_object_mut() {
                    new.insert("player_index".into(), json!(index));
                }
                name_pad(&mut new, &id, &name);
                match place {
                    // A keyboard: its keys mean nothing to a pad.
                    Some(slot) => *slot = new,
                    None => slots.push(new),
                }
            }
        }
        repair_face_buttons(slots);
        write(settings, &target, config)?;
        Ok(Answer::Done)
    }

    fn can_release(&self) -> bool {
        true
    }

    /// Emptied, never removed: the others are copied from one, and none would be left. Not a keyboard, which
    /// is the player's.
    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        let index = format!("Player{player}");
        change(settings, |slot| {
            if slot["player_index"] == index {
                name_pad(slot, "", "");
            }
        })
    }

    /// `set_up` counts by name, before SDL has the pads in their order: two pads that came together would
    /// each play the other's part.
    fn renumber(&self, settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
        if launch.pads.len() < 2 {
            return Ok(());
        }
        let Some(list) = launch.list(SdlVersion::Sdl2) else { return Ok(()) };
        let (mut ids, mut seen) = (BTreeMap::new(), BTreeMap::<String, u8>::new());
        for pad in list.iter() {
            let Some(guid) = ryujinx_guid(&pad.guid) else { continue };
            let rank = seen.entry(guid.clone()).or_default();
            ids.insert(pad.path.as_str(), format!("{rank}-{guid}"));
            *rank += 1;
        }
        let wanted: BTreeMap<String, &String> = launch
            .pads
            .iter()
            .filter_map(|pad| {
                let id = ids.get(same_pad(&list, &pad.device)?.path.as_str())?;
                Some((format!("Player{}", pad.player?), id))
            })
            .collect();
        change(settings, |slot| {
            let id = slot["player_index"].as_str().and_then(|player| wanted.get(player));
            if let Some(id) = id {
                slot["id"] = json!(id);
            }
        })
    }
}

/// The places of the players. `None`: not a file of Ryujinx.
fn slots(config: &mut Value) -> Option<&mut Vec<Value>> {
    let slots = config.get_mut("input_config")?.as_array_mut()?;
    slots.iter().all(Value::is_object).then_some(slots)
}

fn name_pad(slot: &mut Value, id: &str, name: &str) {
    slot["id"] = json!(id);
    slot["name"] = json!(name);
}

/// Changes the pads of a file that can be read.
fn change(settings: &mut Settings<'_>, change: impl Fn(&mut Value)) -> Result<()> {
    let target = settings.target()?;
    let Some(text) = settings.read(&target)? else { return Ok(()) };
    let mut config = serde_json::from_str::<Value>(text).ok();
    let Some(slots) = config.as_mut().and_then(slots) else { return Ok(()) };
    let before = slots.clone();
    slots.iter_mut().filter(|slot| slot["backend"] == PAD).for_each(change);
    if *slots == before { Ok(()) } else { write(settings, &target, config) }
}

fn write(settings: &mut Settings<'_>, target: &str, config: Option<Value>) -> Result<()> {
    settings.write(target, serde_json::to_string_pretty(&config).map_err(anyhow::Error::from)? + "\n")
}

/// Every place, not only the one that is set up: the first settings once had the table of the labels for all.
/// Only a place that has exactly the other table: buttons the player chose are his.
fn repair_face_buttons(slots: &mut [Value]) {
    for slot in slots {
        let is_nintendo = slot["id"].as_str().is_some_and(|id| id.contains(NINTENDO));
        let (wanted, other) = if is_nintendo { (BY_LABEL, BY_PLACE) } else { (BY_PLACE, BY_LABEL) };
        let Some(buttons) = slot.get_mut("right_joycon").and_then(Value::as_object_mut) else { continue };
        let has = |buttons: &Map<String, Value>, (key, value): &(&str, &str)| {
            buttons.get(*key).and_then(Value::as_str) == Some(value)
        };
        if other.iter().all(|button| has(buttons, button)) {
            buttons.extend(wanted.map(|(key, value)| (key.to_owned(), json!(value))));
        }
    }
}

/// SDL's 32 digits as .NET writes a `Guid`: the first three numbers have their bytes the other way round.
/// Bytes 2 and 3 are SDL's checksum of the name, which Ryujinx takes away first.
fn ryujinx_guid(sdl: &str) -> Option<String> {
    let byte = |at: usize| match at {
        2 | 3 => Some("00"),
        _ => sdl.get(at * 2..at * 2 + 2),
    };
    if sdl.len() != 32 || !sdl.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let groups: [&[usize]; 5] = [&[3, 2, 1, 0], &[5, 4], &[7, 6], &[8, 9], &[10, 11, 12, 13, 14, 15]];
    let groups: Option<Vec<String>> =
        groups.iter().map(|group| group.iter().map(|at| byte(*at)).collect()).collect();
    Some(groups?.join("-").to_lowercase())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use platform::Os;

    use super::*;
    use crate::{
        foundation::worker::Deadline,
        packs::{
            Tile, launch_plan,
            pads::{
                renumber,
                scenarios::{DS4, DUALSENSE, LONG, Played, Step, UNKNOWN, XBOX, replay},
            },
        },
    };

    #[test]
    fn the_recorded_scenarios() {
        replay("switch");
    }

    fn on(system: Os) -> Played {
        let pc = Played::on("switch", system);
        crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
        pc
    }

    fn slots_of(pc: &Played) -> Vec<Value> {
        serde_json::from_str::<Value>(&pc.text("Config.json")).unwrap()["input_config"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn ids(pc: &Played) -> Vec<String> {
        slots_of(pc).iter().map(|slot| slot["id"].as_str().unwrap().to_owned()).collect()
    }

    fn put(pc: &Played, change: impl Fn(&mut Value)) {
        let mut config: Value = serde_json::from_str(&pc.text("Config.json")).unwrap();
        change(&mut config);
        let path = crate::packs::config_folder(&pc.server.app, &pc.pack).unwrap().join("Config.json");
        platform::files::write_atomically(&path, config.to_string().as_bytes()).unwrap();
    }

    #[test]
    fn the_guid_loses_its_checksum_and_changes_its_order() {
        let guid = "0-00000003-054c-0000-cc09-000000006800";
        assert_eq!(format!("0-{}", ryujinx_guid(DS4.guid).unwrap()), guid);
        assert_eq!(ryujinx_guid(""), None);
        assert_eq!(ryujinx_guid(&"é".repeat(16)), None);
    }

    /// Two places with one id made one pad play for two.
    #[test]
    fn a_pad_that_changes_player_leaves_its_former_place() {
        for system in [Os::Linux, Os::Windows] {
            let mut pc = on(system);
            pc.step(&Step::Set(2, &DS4, 0));
            pc.step(&Step::Set(1, &DS4, 0));
            let ids = ids(&pc);
            assert_eq!(ids.iter().filter(|id| id.starts_with("0-")).count(), 1, "{ids:?}");
            assert!(pc.step(&Step::Set(1, &UNKNOWN, 0))[0].contains("does not see"));
        }
    }

    #[test]
    fn a_nintendo_pad_has_its_buttons_by_what_is_printed_on_them() {
        static PRO: crate::packs::pads::scenarios::Model = crate::packs::pads::scenarios::Model {
            ids: (0x057e, 0x2009),
            name: Some("Nintendo Switch Pro Controller"),
            guid: "030000007e0500000920000000006800",
        };
        let mut pc = on(Os::Linux);
        pc.step(&Step::Set(1, &PRO, 0));
        let button = |pc: &Played, player: &str| {
            let slots = slots_of(pc);
            let slot = slots.iter().find(|slot| slot["player_index"] == player).unwrap();
            slot["right_joycon"]["button_a"].clone()
        };
        assert_eq!(button(&pc, "Player1"), "A");
        pc.step(&Step::Set(1, &DS4, 0));
        assert_eq!(button(&pc, "Player1"), "B");

        // His own choice stays.
        put(&pc, |config| config["input_config"][0]["right_joycon"]["button_a"] = json!("Back"));
        let chosen = slots_of(&pc)[0]["player_index"].as_str().unwrap().to_owned();
        pc.step(&Step::Set(1, &PRO, 0));
        assert_eq!(button(&pc, &chosen), "Back");
    }

    #[test]
    fn a_keyboard_gives_its_place_and_a_file_that_is_not_ryujinx_s_is_left() {
        let mut pc = on(Os::Linux);
        put(&pc, |config| {
            let mut keyboard = config["input_config"][0].clone();
            keyboard["backend"] = json!("WindowKeyboard");
            keyboard["player_index"] = json!("Player1");
            config["input_config"].as_array_mut().unwrap().insert(0, keyboard);
        });
        crate::packs::pads::release(&pc.server.app, &pc.pack, 1, &[], &Deadline::after(LONG)).unwrap();
        assert_eq!(slots_of(&pc)[0]["backend"], "WindowKeyboard");
        pc.step(&Step::Set(1, &DS4, 0));
        assert_eq!(slots_of(&pc)[0]["backend"], PAD);

        for text in [json!({"input_config": {}}), json!([]), json!({"input_config": [1]})] {
            put(&pc, |config| *config = text.clone());
            assert!(pc.step(&Step::Set(1, &DS4, 0))[0].contains("not one of Ryujinx"));
        }
    }

    /// Two pads of one model that SDL lists the other way round.
    #[test]
    fn the_ranks_are_those_of_ryujinx_s_own_sdl_at_the_launch() {
        for system in [Os::Linux, Os::Windows] {
            let mut pc = on(system);
            pc.step(&Step::Set(2, &XBOX, 1));
            pc.step(&Step::Set(1, &XBOX, 0));
            pc.step(&Step::Set(3, &DUALSENSE, 0));
            let app = &pc.server.app;
            let tile = Tile::of_pack(&pc.pack, crate::packs::launcher_here(app, &pc.pack));
            let plan = launch_plan(app, &tile, Some(Path::new("/roms/x.xci"))).unwrap();
            let pads = [(1, &XBOX, 0), (2, &XBOX, 1), (3, &DUALSENSE, 0)]
                .map(|(player, model, twin)| pc.pad(player, model, twin));
            renumber(app, &plan, &pads, &Deadline::after(LONG)).unwrap();
            let rank = |player: &str| {
                let slots = slots_of(&pc);
                let slot = slots.iter().find(|slot| slot["player_index"] == player).unwrap();
                slot["id"].as_str().unwrap()[..1].to_owned()
            };
            assert_eq!(["Player1", "Player2", "Player3"].map(rank), ["1", "0", "0"]);
        }
    }
}
