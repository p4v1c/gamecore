//! Cemu: `controllerProfiles/controller0.xml` is player 1. Its `<uuid>` is a rank among equal pads and the GUID
//! of Cemu's own SDL2, compared exactly. The `<button>` numbers are SDL's roles, not those of the pad, so one
//! table fits every pad but for the face buttons, and little more than the identity is written.

use std::collections::BTreeSet;

use platform::{Os, SdlVersion};
use regex::{Captures, Regex};

use crate::{
    foundation::errors::Result,
    packs::pads::{Answer, Pad, PadCode, Settings},
};

/// The three lines Cemu writes together. Another `<api>` is the owner's own choice.
const IDENTITY: &str = r"(<api>SDLController</api>\s*<uuid>)([^<]*)(</uuid>\s*<display_name>)[^<]*";
const FACE: &str = "<button>([0-3])</button>";
const ENTRY: &str = r"<mapping>(\d+)</mapping>\s*<button>(\d+)</button>";

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let name = settings.target()?;
        let Some(text) = settings.read(&name)?.map(str::to_owned) else { return Ok(Answer::Done) };
        let is_linux = settings.system() == Os::Linux;
        // On Windows SDL is inside Cemu's program. GameCore's gives the same GUID: both read a pad by the same
        // driver.
        let seen = if is_linux { pad.seen_by(SdlVersion::Sdl2)? } else { pad.seen_by_gamecore()? };
        let Some(seen) = seen.filter(|seen| !seen.guid.is_empty()) else {
            return Ok(Answer::Skipped(format!("SDL does not list {}", pad.pad.label)));
        };
        let seed = settings.seed(&name)?.unwrap_or_default();
        let identity = Regex::new(IDENTITY)?;
        let former = identity.captures(&text).and_then(|found| found.get(2)).map(|uuid| uuid.as_str());
        // Cemu saves the file without its table when no pad was there to load. And the first settings of the
        // former Linux edition had the numbers of another API, where A is the left of the cross.
        let is_unused = !text.contains("<controller>") || (is_linux && former == Some(""));
        // GameCore never wrote this file on Linux: a table that is not ours was made by hand for that pad.
        if is_linux
            && !is_unused
            && table(&text)? != table(&seed)?
            && table(&text)? != table(&neighbours(&seed)?)?
        {
            return Ok(Answer::Done);
        }
        let base = if is_unused { &seed } else { &text };
        let (uuid, shown) = (format!("0_{}", seen.guid), pad.pad.sdl_name.as_ref().unwrap_or(&pad.pad.label));
        let mut new = identity
            .replace(base, |found: &Captures<'_>| {
                format!("{}{uuid}{}{}", &found[1], &found[3], escape(shown))
            })
            .into_owned();
        let former = identity.captures(base).map(|found| found[2].to_owned());
        if former.is_some_and(|former| is_nintendo(&former) != is_nintendo(&uuid)) {
            new = neighbours(&new)?;
        }
        settings.write(&name, new)?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, _pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        settings.change(&settings.target()?, |_| Ok(block.to_owned()))?;
        Ok(Some(Answer::Done))
    }
}

/// The vendor is the fifth and the sixth byte of a GUID.
fn is_nintendo(uuid: &str) -> bool {
    uuid.split_once('_').is_some_and(|(_, guid)| guid.get(8..12) == Some("7e05"))
}

/// SDL names the A, B, X and Y of a Nintendo pad by their labels, and every other pad's by their place: from
/// one kind to the other, the same place is the neighbour.
fn neighbours(text: &str) -> Result<String> {
    let swapped = |found: &Captures<'_>| {
        let other = match &found[1] {
            "0" => "1",
            "1" => "0",
            "2" => "3",
            _ => "2",
        };
        format!("<button>{other}</button>")
    };
    Ok(Regex::new(FACE)?.replace_all(text, swapped).into_owned())
}

/// Without their order, which Cemu does not keep.
fn table(text: &str) -> Result<BTreeSet<(String, String)>> {
    let entry = Regex::new(ENTRY)?;
    Ok(entry.captures_iter(text).map(|found| (found[1].to_owned(), found[2].to_owned())).collect())
}

fn escape(name: &str) -> String {
    name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use platform::files;
    use serde_json::json;

    use super::*;
    use crate::{
        foundation::worker::Deadline,
        packs::{
            config_folder,
            pads::{
                PadOutcome, generate, restore,
                scenarios::{LONG, Model, Played},
            },
        },
    };

    const FILE: &str = "controllerProfiles/controller0.xml";
    const XBOX: Model = Model {
        ids: (0x045e, 0x028e),
        name: Some("XInput <Controller>"),
        guid: "030000005e0400008e02000000007801",
    };
    const SWITCH: Model = Model {
        ids: (0x057e, 0x2009),
        name: Some("Nintendo Switch Pro Controller"),
        guid: "030000007e0500000920000000006800",
    };
    const SYSTEMS: [Os; 2] = [Os::Linux, Os::Windows];

    struct Pc(Played);

    impl Pc {
        fn on(system: Os) -> Self {
            let pc = Played::on("cemu", system);
            crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
            Self(pc)
        }

        /// GameCore keeps the answer of its SDL2 for some seconds: here a new pad is a new question.
        fn set(&self, model: &Model) -> PadOutcome {
            let app = &self.0.server.app;
            app.controllers.sdl.forget();
            let pads = json!([{"vendor": model.ids.0, "product": model.ids.1, "guid": model.guid, "name": "",
                "path": "/fake/1", "address": null, "axes": 6, "mapping": ""}]);
            self.0.server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": pads})).unwrap();
            generate(app, &self.0.pack, 1, &self.0.pad(1, model, 0), &Deadline::after(LONG)).unwrap()
        }

        fn write(&self, text: &str) {
            let folder = config_folder(&self.0.server.app, &self.0.pack).unwrap();
            files::write_atomically(&folder.join(FILE), text.as_bytes()).unwrap();
        }

        fn text(&self) -> String {
            self.0.text(FILE)
        }

        fn buttons(&self) -> Vec<u8> {
            let table = table(&self.text()).unwrap();
            let mut table: Vec<(u8, u8)> =
                table.iter().map(|(at, button)| (at.parse().unwrap(), button.parse().unwrap())).collect();
            table.sort_unstable();
            table.into_iter().map(|(_, button)| button).collect()
        }
    }

    /// a 0, b 1, x 2, y 3, back 4, start 6, stick clicks 7 and 8, shoulders 9 and 10, cross 11 to 14.
    const TABLE: [u8; 24] =
        [1, 0, 3, 2, 9, 10, 42, 43, 6, 4, 11, 12, 13, 14, 7, 8, 45, 39, 44, 38, 47, 41, 46, 40];

    #[test]
    fn a_new_pc_has_a_gamepad_with_sound_and_the_name_of_the_pad() {
        for system in SYSTEMS {
            let pc = Pc::on(system);
            assert!(pc.0.text("settings.xml").contains("<TVDevice>default</TVDevice>"));
            assert!(matches!(pc.set(&XBOX), PadOutcome::Written(_)));
            let text = pc.text();
            assert!(text.contains("<type>Wii U GamePad</type>"));
            assert!(text.contains("<uuid>0_030000005e0400008e02000000007801</uuid>"));
            assert!(text.contains("<display_name>XInput &lt;Controller&gt;</display_name>"));
            assert_eq!(pc.buttons(), TABLE);
            assert_eq!(pc.set(&XBOX), PadOutcome::Nothing, "written once");
        }
    }

    #[test]
    fn a_nintendo_pad_is_bound_by_its_labels() {
        for system in SYSTEMS {
            let pc = Pc::on(system);
            pc.set(&XBOX);
            let before = pc.text();
            pc.set(&SWITCH);
            assert_eq!(pc.buttons()[..5], [0, 1, 2, 3, 9]);
            pc.set(&XBOX);
            assert_eq!(pc.text(), before);
        }
    }

    #[test]
    fn a_table_made_by_hand_keeps_its_buttons() {
        for system in SYSTEMS {
            let pc = Pc::on(system);
            pc.set(&XBOX);
            let mine = pc.text().replacen("<button>1</button>", "<button>0</button>", 1);
            pc.write(&mine);
            pc.set(&SWITCH);
            match system {
                Os::Linux => assert_eq!(pc.text(), mine),
                Os::Windows => {
                    assert!(pc.text().contains(SWITCH.guid));
                    assert_eq!(pc.buttons()[..4], [1, 1, 2, 3], "its places, by the labels of that pad");
                }
            }
        }
    }

    #[test]
    fn a_file_without_a_table_has_ours() {
        for system in SYSTEMS {
            let pc = Pc::on(system);
            pc.write("<emulated_controller>\n\t<type>Wii U GamePad</type>\n</emulated_controller>\n");
            pc.set(&XBOX);
            assert_eq!(pc.buttons(), TABLE);
        }
    }

    /// The first settings of the Linux edition: A was the left of the cross.
    #[test]
    fn the_wrong_table_of_the_former_linux_edition_is_replaced() {
        let pc = Pc::on(Os::Linux);
        pc.write(&pc.text().replacen("<button>1</button>", "<button>13</button>", 1));
        pc.set(&XBOX);
        assert_eq!(pc.buttons(), TABLE);
    }

    #[test]
    fn another_api_and_a_pad_sdl_does_not_list_change_nothing() {
        for system in SYSTEMS {
            let pc = Pc::on(system);
            let seed = pc.text();
            let unlisted = Model { ids: XBOX.ids, name: None, guid: "" };
            assert!(matches!(pc.set(&unlisted), PadOutcome::Skipped(_)));
            assert_eq!(pc.text(), seed);
            let mine = seed.replace("SDLController", "Keyboard");
            pc.write(&mine);
            assert_eq!(pc.set(&XBOX), PadOutcome::Nothing);
            assert_eq!(pc.text(), mine);
        }
    }

    #[test]
    fn a_file_made_by_hand_is_given_back_whole() {
        let pc = Pc::on(Os::Linux);
        let (app, pad) = (&pc.0.server.app, pc.0.pad(1, &XBOX, 0));
        let mine = "<emulated_controller>mine</emulated_controller>";
        restore(app, &pc.0.pack, 1, &pad, mine, &Deadline::after(LONG)).unwrap();
        assert_eq!(pc.text(), mine);
    }
}
