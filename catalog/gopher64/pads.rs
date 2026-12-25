//! Rosalie's Mupen GUI (RMG): one `Input Plugin Profile` of `mupen64plus.cfg` for each of the four sockets.
//! The console kept the id of its former emulator.
//!
//! RMG gives a socket the pad whose `DeviceGuid` is that one, or the pad whose name, path and serial are all
//! those of the profile, as its own SDL3 writes them. On Windows a path changes with the USB port and the
//! GUID says all. On Linux the three are written: versions before 0.9.1 know nothing else.

use platform::{Os, SdlPad, SdlVersion};

use crate::{
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Pad, PadCode, Settings},
    },
};

const PROFILE: &str = "Rosalie's Mupen GUI - Input Plugin Profile ";
/// The control, then `InputType`, `Name`, `Data` and `ExtraData`: the generic profile of RMG's own
/// `InputProfileDB.json`. A type 0 is a button and 1 an axis, by SDL's role and not by the number of the pad:
/// one table fits them all.
const BINDINGS: [(&str, [&str; 4]); 18] = [
    ("A", ["0", "a", "0", "0"]),
    // Left of A, as on the N64: SDL's x, not its b.
    ("B", ["0", "x", "2", "0"]),
    ("Start", ["0", "start", "6", "0"]),
    ("DpadUp", ["0", "dpup", "11", "0"]),
    ("DpadDown", ["0", "dpdown", "12", "0"]),
    ("DpadLeft", ["0", "dpleft", "13", "0"]),
    ("DpadRight", ["0", "dpright", "14", "0"]),
    ("LeftTrigger", ["0", "leftshoulder", "9", "0"]),
    ("RightTrigger", ["0", "rightshoulder", "10", "0"]),
    ("ZTrigger", ["1", "lefttrigger+", "4", "1"]),
    ("CButtonUp", ["1", "righty-", "3", "0"]),
    ("CButtonDown", ["1", "righty+", "3", "1"]),
    ("CButtonLeft", ["1", "rightx-", "2", "0"]),
    ("CButtonRight", ["1", "rightx+", "2", "1"]),
    ("AnalogStickUp", ["1", "lefty-", "1", "0"]),
    ("AnalogStickDown", ["1", "lefty+", "1", "1"]),
    ("AnalogStickLeft", ["1", "leftx-", "0", "0"]),
    ("AnalogStickRight", ["1", "leftx+", "0", "1"]),
];
const FIELDS: [&str; 4] = ["InputType", "Name", "Data", "ExtraData"];

type Keys = Vec<(String, String)>;

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let is_linux = settings.system() == Os::Linux;
        // The label is not what RMG compares, and on Linux it compares the name.
        let name = pad.pad.sdl_name.as_ref().or((!is_linux).then_some(&pad.pad.label));
        let Some(name) = name else {
            return Ok(Answer::Skipped(format!("SDL3 has no name for {}", pad.pad.label)));
        };
        let Some(device) = device_of(settings, pad)? else { return Ok(not_listed(pad)) };
        let mut keys = held_by(name);
        keys.extend(device);
        keys.extend(bindings(|value| value));
        settings.change(&settings.target()?, |text| Ok(set_port(text, pad.player, &keys)))?;
        Ok(Answer::Done)
    }

    fn restore(&self, settings: &mut Settings<'_>, pad: &Pad<'_>, block: &str) -> Result<Option<Answer>> {
        // The oldest ones hold the four sockets, and only one of them was used.
        let is_used = |(header, _): &(&str, &str)| header.starts_with(PROFILE) && has_pad(block, header);
        let Some((saved, _)) = ini::sections(block).into_iter().find(is_used) else { return Ok(None) };
        let Some(device) = device_of(settings, pad)? else { return Ok(Some(not_listed(pad))) };
        let mut keys = Keys::new();
        if settings.system() == Os::Windows {
            keys = held_by(pad.pad.sdl_name.as_ref().unwrap_or(&pad.pad.label));
        }
        keys.extend(device);
        let body = ini::body(block, saved).unwrap_or_default();
        settings.change(&settings.target()?, |text| {
            Ok(set_port(&ini::set_body(text, &header(pad.player), body), pad.player, &keys))
        })?;
        Ok(Some(Answer::Done))
    }

    fn can_release(&self) -> bool {
        true
    }

    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        let mut keys = identity("False", "None", "0");
        keys.extend(["DevicePath", "DeviceSerial", "DeviceGuid"].map(|key| (key.to_owned(), quoted(""))));
        keys.extend(bindings(|_| ""));
        settings.change(&settings.target()?, |text| {
            Ok(if has_pad(text, &header(player)) { set_port(text, player, &keys) } else { text.to_owned() })
        })?;
        Ok(())
    }
}

fn not_listed(pad: &Pad<'_>) -> Answer {
    Answer::Skipped(format!("the emulator does not list {}", pad.pad.label))
}

fn header(player: u8) -> String {
    format!("{PROFILE}{}", player.saturating_sub(1))
}

fn quoted(value: &str) -> String {
    format!("\"{value}\"")
}

/// `PluggedIn` is what puts a pad in the socket: without it the game asks for one, whatever the rest says.
fn identity(is_plugged: &str, name: &str, kind: &str) -> Keys {
    [("PluggedIn", is_plugged.to_owned()), ("DeviceName", quoted(name)), ("DeviceType", kind.to_owned())]
        .map(|(key, value)| (key.to_owned(), value))
        .into()
}

fn held_by(name: &str) -> Keys {
    /// `InputDeviceType::Joystick`.
    const JOYSTICK: &str = "4";
    identity("True", name, JOYSTICK)
}

fn bindings(value: impl Fn(&'static str) -> &'static str) -> Keys {
    let of_control = |(control, values): (&str, [&'static str; 4])| {
        let set = |(field, given): (&str, &'static str)| (format!("{control}_{field}"), quoted(value(given)));
        FIELDS.into_iter().zip(values).map(set).collect::<Keys>()
    };
    BINDINGS.into_iter().flat_map(of_control).collect()
}

fn set_port(text: &str, player: u8, keys: &[(String, String)]) -> String {
    let header = header(player);
    let keys: Vec<_> = keys.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
    ini::set_keys(text, &header, &keys).unwrap_or_else(|| {
        let with_section = ini::set_body(text, &header, "");
        ini::set_keys(&with_section, &header, &keys).unwrap_or(with_section)
    })
}

fn has_pad(text: &str, header: &str) -> bool {
    let name = ini::value(text, header, "DeviceName").map(|name| name.trim_matches('"').trim());
    !matches!(name, None | Some("" | "None"))
}

/// What tells this pad from the others. `None`: RMG's own SDL3 does not list it.
fn device_of(settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Option<Keys>> {
    let (path, serial, guid) = if settings.system() == Os::Linux {
        let Some(seen) = pad.seen_by(SdlVersion::Sdl3)?.filter(|seen| !seen.path.is_empty()) else {
            return Ok(None);
        };
        (seen.path, seen.serial, String::new())
    } else {
        // A path left there could be the pad of another player tomorrow.
        let listed = pad.list(SdlVersion::Sdl3)?;
        let name = settings.target()?;
        let Some(guid) = guid_of(pad, &listed, settings.read(&name)?.unwrap_or_default()) else {
            return Ok(None);
        };
        (String::new(), String::new(), guid)
    };
    let keys = [("DevicePath", path), ("DeviceSerial", serial), ("DeviceGuid", guid)];
    Ok(Some(keys.map(|(key, value)| (key.to_owned(), quoted(&value))).into()))
}

/// `<GUID>/<rank>`: RMG counts the pads that have the same GUID, in SDL's order.
fn guid_of(pad: &Pad<'_>, listed: &[SdlPad], text: &str) -> Option<String> {
    let wanted = &pad.pad.device;
    let is_model = |seen: &&SdlPad| (seen.vendor, seen.product) == (wanted.vendor, wanted.product);
    let model: Vec<_> = listed.iter().filter(is_model).map(|seen| (&seen.path, &seen.guid)).collect();
    let (_, first) = model.first()?;
    // Where the paths say nothing: after those the lower sockets hold. One cable and one Bluetooth pad of a
    // model have two GUIDs, which name it alike.
    let is_taken = |player: &u8| {
        let held = ini::value(text, &header(*player), "DeviceGuid").unwrap_or_default().trim_matches('"');
        held.contains('/') && held.get(8..20) == first.get(8..20)
    };
    let after = (1..pad.player).filter(is_taken).count().min(model.len() - 1);
    let is_same =
        |(path, _): &(&String, &String)| !path.is_empty() && path.eq_ignore_ascii_case(&wanted.path);
    let at = model.iter().position(is_same).unwrap_or(after);
    let (_, guid) = model.get(at)?;
    let rank = model.iter().take(at).filter(|(_, other)| other == guid).count();
    Some(format!("{guid}/{rank}"))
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
                PadOutcome, generate, release, restore,
                scenarios::{DS4, LONG, Model, Played, UNKNOWN},
            },
        },
    };

    const FILE: &str = "mupen64plus.cfg";
    const XBOX: Model = Model {
        ids: (0x045e, 0x028e),
        name: Some("Xbox 360 Controller"),
        guid: "03001e9f5e0400008e02000000007801",
    };
    // SDL3 writes the transport in the first byte: 03 USB, 05 Bluetooth.
    const USB: &str = "03008fe54c050000cc09000000006800";
    const BLUETOOTH: &str = "05008fe54c050000cc09000000006800";

    struct Pc(Played);

    impl Pc {
        fn on(system: Os) -> Self {
            let pc = Played::on("gopher64", system);
            crate::emulators::testing::pretend_installed(&pc.server.app, &pc.pack.id);
            Self(pc)
        }

        /// What RMG's SDL3 lists: the model, the GUID, the path, the serial.
        fn lists(&self, pads: &[(&Model, &str, &str, &str)]) {
            let pads: Vec<_> = pads
                .iter()
                .map(|(model, guid, path, serial)| {
                    json!({"vendor": model.ids.0, "product": model.ids.1, "guid": guid, "name": "", "path": path,
                        "address": null, "serial": serial, "axes": 6, "mapping": ""})
                })
                .collect();
            self.0.server.pc().happen("sdl-answers", &json!({"version": "sdl3", "pads": pads})).unwrap();
        }

        fn set(&self, player: u8, model: &Model) -> PadOutcome {
            let pad = self.0.pad(player, model, 0);
            generate(&self.0.server.app, &self.0.pack, player, &pad, &Deadline::after(LONG)).unwrap()
        }

        fn restore(&self, player: u8, model: &Model, block: &str) -> Option<PadOutcome> {
            let pad = self.0.pad(player, model, 0);
            restore(&self.0.server.app, &self.0.pack, player, &pad, block, &Deadline::after(LONG)).unwrap()
        }

        fn free(&self, player: u8) -> Vec<String> {
            release(&self.0.server.app, &self.0.pack, player, &[], &Deadline::after(LONG)).unwrap()
        }

        fn text(&self) -> String {
            self.0.text(FILE)
        }

        fn value(&self, player: u8, key: &str) -> String {
            let text = self.text();
            ini::value(&text, &header(player), key).unwrap_or("none").trim_matches('"').to_owned()
        }
    }

    #[test]
    fn a_pad_is_in_its_socket_with_every_control() {
        for system in [Os::Linux, Os::Windows] {
            let pc = Pc::on(system);
            let seed = pc.text();
            pc.lists(&[(&DS4, USB, "/fake/2", "40:1B:5F:00:00:01")]);
            assert_eq!(pc.set(2, &DS4), PadOutcome::Written("gopher64: configured P2".into()));
            assert_eq!(pc.set(2, &DS4), PadOutcome::Nothing, "written once");
            assert_eq!(
                ["PluggedIn", "DeviceName", "DeviceType"].map(|key| pc.value(2, key)),
                ["True", "PS4 Controller", "4"]
            );
            let place = ["DevicePath", "DeviceSerial", "DeviceGuid"].map(|key| pc.value(2, key));
            match system {
                Os::Linux => {
                    assert_eq!(place, ["/fake/2", "40:1B:5F:00:00:01", ""], "the serial as RMG writes it")
                }
                Os::Windows => assert_eq!(place, ["", "", &format!("{USB}/0")]),
            }
            let lines = "B_InputType = \"0\"\nB_Name = \"x\"\nB_Data = \"2\"\nB_ExtraData = \"0\"\n";
            assert!(pc.text().contains(lines));
            assert_eq!(
                (pc.value(2, "ZTrigger_InputType"), pc.value(2, "ZTrigger_Data")),
                ("1".into(), "4".into())
            );
            assert_eq!(pc.value(2, "Deadzone"), "9", "the owner's to tune");
            for other in [header(1), header(3), "Core".into()] {
                assert_eq!(ini::section(&pc.text(), &other), ini::section(&seed, &other));
            }
        }
    }

    #[test]
    fn a_socket_nobody_holds_is_empty_again() {
        for system in [Os::Linux, Os::Windows] {
            let pc = Pc::on(system);
            assert_eq!(pc.free(1), Vec::<String>::new(), "it is empty already");
            pc.lists(&[(&DS4, USB, "/fake/1", "")]);
            pc.set(1, &DS4);
            assert_eq!(pc.free(1), ["gopher64: released P1"]);
            assert_eq!(
                ["PluggedIn", "DeviceName", "DeviceType", "DevicePath", "DeviceGuid", "A_Data"]
                    .map(|key| pc.value(1, key)),
                ["False", "None", "0", "", "", ""]
            );
        }
    }

    #[test]
    fn equal_pads_on_windows_are_told_apart_by_their_rank() {
        for (second, expected) in [(USB, format!("{USB}/1")), (BLUETOOTH, format!("{BLUETOOTH}/0"))] {
            let pc = Pc::on(Os::Windows);
            pc.lists(&[(&DS4, USB, "", ""), (&XBOX, XBOX.guid, "", ""), (&DS4, second, "", "")]);
            pc.set(1, &DS4);
            pc.set(2, &XBOX);
            pc.set(3, &DS4);
            assert_eq!(
                [1, 2, 3].map(|player| pc.value(player, "DeviceGuid")),
                [format!("{USB}/0"), format!("{}/0", XBOX.guid), expected]
            );
        }
    }

    /// SDL does not list the pads in the order of the players.
    #[test]
    fn the_path_says_which_of_two_equal_pads_it_is() {
        let pc = Pc::on(Os::Windows);
        pc.lists(&[(&DS4, USB, "/FAKE/2", ""), (&DS4, USB, "/fake/1", "")]);
        pc.set(1, &DS4);
        pc.set(2, &DS4);
        assert_eq!(
            [1, 2].map(|player| pc.value(player, "DeviceGuid")),
            [format!("{USB}/1"), format!("{USB}/0")]
        );
    }

    #[test]
    fn the_pad_that_stays_takes_the_first_rank() {
        let pc = Pc::on(Os::Windows);
        pc.lists(&[(&DS4, USB, "", ""), (&DS4, USB, "", "")]);
        pc.set(1, &DS4);
        pc.set(2, &DS4);
        pc.lists(&[(&DS4, USB, "", "")]);
        pc.free(1);
        pc.set(2, &DS4);
        assert_eq!(pc.value(2, "DeviceGuid"), format!("{USB}/0"));
    }

    #[test]
    fn a_pad_rmg_cannot_match_changes_nothing() {
        for system in [Os::Linux, Os::Windows] {
            let pc = Pc::on(system);
            let seed = pc.text();
            pc.lists(&[(&XBOX, XBOX.guid, "/fake/9", "")]);
            assert!(matches!(pc.set(1, &DS4), PadOutcome::Skipped(_)));
            assert_eq!(pc.text(), seed);
        }
        let pc = Pc::on(Os::Linux);
        pc.lists(&[(&UNKNOWN, USB, "/fake/1", "")]);
        assert!(matches!(pc.set(1, &UNKNOWN), PadOutcome::Skipped(_)), "nobody knows its name");
    }

    #[test]
    fn a_file_without_the_section_gets_one() {
        let pc = Pc::on(Os::Linux);
        let folder = config_folder(&pc.0.server.app, &pc.0.pack).unwrap();
        files::write_atomically(&folder.join(FILE), b"[Core]\nVersion = 1.01\n").unwrap();
        pc.lists(&[(&DS4, USB, "/fake/1", "")]);
        pc.set(1, &DS4);
        assert_eq!(pc.value(1, "PluggedIn"), "True");
        assert!(pc.text().starts_with("[Core]\nVersion = 1.01\n"));
    }

    /// The four sockets, as the oldest version kept them: only the one that was used counts.
    #[test]
    fn a_mapping_made_by_hand_goes_to_the_socket_of_the_player() {
        let profile = |port: u8, name: &str, button: &str| {
            format!(
                "[{PROFILE}{port}]\n\nPluggedIn = True\nDeviceName = \"{name}\"\nDevicePath = \"/dev/hidraw0\"\n\
                    DeviceSerial = \"old\"\nA_Name = \"{button}\"\n\n"
            )
        };
        let old = format!(
            "[Rosalie's Mupen GUI - Input Plugin]\n\n{}{}",
            profile(0, "None", ""),
            profile(1, "Mine", "cross")
        );
        for system in [Os::Linux, Os::Windows] {
            let pc = Pc::on(system);
            pc.lists(&[(&DS4, USB, "/fake/3", "02:00")]);
            assert!(matches!(pc.restore(3, &DS4, old.trim_end()), Some(PadOutcome::Written(_))));
            assert_eq!(pc.value(3, "A_Name"), "cross");
            let place =
                ["DeviceName", "DevicePath", "DeviceSerial", "DeviceGuid"].map(|key| pc.value(3, key));
            match system {
                Os::Linux => assert_eq!(place, ["Mine", "/fake/3", "02:00", ""]),
                Os::Windows => assert_eq!(place, ["PS4 Controller", "", "", &format!("{USB}/0")]),
            }
            assert_eq!(pc.value(4, "DeviceName"), "None", "the next section is whole");
            assert_eq!(pc.restore(3, &DS4, &profile(0, "None", "")), None);
        }
    }
}
