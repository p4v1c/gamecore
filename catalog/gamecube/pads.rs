//! Dolphin, for GameCube and Wii. It names a pad `SDL/<n>/<name>`: the name its SDL3 gives, and how many of
//! that name come before. Everything else goes by the place of a button, and fits every pad.

use std::sync::LazyLock;

use platform::Os;
use regex::Regex;

use crate::{
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Pad, PadCode, Settings},
    },
};

const GAMECUBE: &str = "GCPadNew.ini";
const WII: &str = "WiimoteNew.ini";
const PORTS: std::ops::RangeInclusive<u8> = 1..=4;

/// No `Calibration`: it is the measure of one stick, and Dolphin does without. No `Modifier`: that is a key.
const GAMECUBE_BUTTONS: &str = "\
Buttons/A = `Button S`
Buttons/B = `Button E`
Buttons/X = `Button W`
Buttons/Y = `Button N`
Buttons/Z = Back
Buttons/Start = Start
D-Pad/Up = `Pad N`
D-Pad/Down = `Pad S`
D-Pad/Left = `Pad W`
D-Pad/Right = `Pad E`
Main Stick/Up = `Left Y+`
Main Stick/Down = `Left Y-`
Main Stick/Left = `Left X-`
Main Stick/Right = `Left X+`
C-Stick/Up = `Right Y+`
C-Stick/Down = `Right Y-`
C-Stick/Left = `Right X-`
C-Stick/Right = `Right X+`
Triggers/L = `Shoulder L`
Triggers/R = `Shoulder R`
Triggers/L-Analog = `Trigger L`
Triggers/R-Analog = `Trigger R`
";

/// The right stick points and tilts: no game asks for both at once.
const WII_BUTTONS: &str = "\
Buttons/A = `Button S`
Buttons/B = `Trigger R`
Buttons/1 = `Button W`
Buttons/2 = `Button N`
Buttons/- = `Back`
Buttons/+ = `Start`
Buttons/Home = `Thumb R`
D-Pad/Up = `Pad N`
D-Pad/Down = `Pad S`
D-Pad/Left = `Pad W`
D-Pad/Right = `Pad E`
IR/Up = `Right Y+`
IR/Down = `Right Y-`
IR/Left = `Right X-`
IR/Right = `Right X+`
Tilt/Forward = `Right Y+`
Tilt/Backward = `Right Y-`
Tilt/Left = `Right X-`
Tilt/Right = `Right X+`
Shake/X = `Button E`
Shake/Y = `Button E`
Shake/Z = `Button E`
Extension = Nunchuk
Nunchuk/Buttons/C = `Shoulder L`
Nunchuk/Buttons/Z = `Trigger L`
Nunchuk/Stick/Up = `Left Y+`
Nunchuk/Stick/Down = `Left Y-`
Nunchuk/Stick/Left = `Left X-`
Nunchuk/Stick/Right = `Left X+`
Nunchuk/Stick/Calibration = 100.00 141.42 100.00 141.42 100.00 141.42 100.00 141.42
Nunchuk/Shake/X = `Shoulder R`
Nunchuk/Shake/Y = `Shoulder R`
Nunchuk/Shake/Z = `Shoulder R`
";

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let Some(name) = &pad.pad.sdl_name else {
            let why =
                format!("nobody knows how SDL names {}: player {} is left alone", pad.pad.label, pad.player);
            return Ok(Answer::Skipped(why));
        };
        let device = format!("SDL/{}/{name}", pad.pad.twin);
        settings.change(GAMECUBE, |text| Ok(with_port(text, pad.player, &device)))?;
        settings.change(WII, |text| {
            let body = format!("Source = 1\nDevice = {device}\n{WII_BUTTONS}");
            Ok(ini::set_body(text, &format!("Wiimote{}", pad.player), &body))
        })?;
        Ok(Answer::Done)
    }

    fn can_release(&self) -> bool {
        true
    }

    /// A Wii Remote stays connected for the game when its pad has left, so it is taken away by name: without
    /// `Source`, Dolphin gives the first player one that nothing moves. A GameCube port would share the next
    /// pad of that name.
    fn release(&self, settings: &mut Settings<'_>, player: u8, _occupied: &[u8]) -> Result<()> {
        let nothing = match settings.system() {
            Os::Linux => "XInput2/0/Virtual core pointer",
            Os::Windows => "DInput/0/Keyboard Mouse",
        };
        settings.change(WII, |text| {
            let body = format!("Source = 0\nDevice = {nothing}\n");
            Ok(ini::set_body(text, &format!("Wiimote{player}"), &body))
        })?;
        settings.change(GAMECUBE, |text| {
            let header = port(player);
            let body = ini::body(text, &header).filter(|body| device_of(body).starts_with("SDL/"));
            Ok(body
                .map_or_else(|| text.to_owned(), |body| ini::set_body(text, &header, &with_device(body, ""))))
        })?;
        Ok(())
    }
}

fn port(player: u8) -> String {
    format!("GCPad{player}")
}

/// The player's own buttons when they are those of a pad, else those of another port, else ours.
fn with_port(text: &str, player: u8, device: &str) -> String {
    let real = |player: u8| ini::body(text, &port(player)).filter(|body| is_of_a_pad(body));
    let others = || PORTS.filter(|other| *other != player);
    let source = real(player).or_else(|| others().find_map(real)).unwrap_or(GAMECUBE_BUTTONS);
    let kept: String = source.split_inclusive('\n').filter(|line| !is_of_one_stick(line)).collect();
    let mut text = ini::set_body(text, &port(player), &with_device(&kept, device));
    // One pad in two ports would move two characters.
    for other in others() {
        if let Some(body) = ini::body(&text, &port(other)).filter(|body| device_of(body) == device) {
            text = ini::set_body(&text, &port(other), &with_device(body, ""));
        }
    }
    text
}

/// A measure of the stick it was made on, or a key that makes a stick shorter.
fn is_of_one_stick(line: &str) -> bool {
    let Some((key, value)) = line.split_once('=') else { return false };
    let key = key.trim_end();
    key.ends_with("/Calibration") || (key.ends_with("/Modifier") && value.trim().starts_with('`'))
}

fn device_of(body: &str) -> &str {
    let values = || body.lines().filter_map(|line| line.split_once('='));
    values().find(|(key, _)| key.trim() == "Device").map_or("", |(_, value)| value.trim())
}

/// Empty: no device at all.
fn with_device(body: &str, device: &str) -> String {
    let line = if device.is_empty() { "Device =".to_owned() } else { format!("Device = {device}") };
    let mut is_named = false;
    let mut lines: Vec<String> = Vec::new();
    for old in body.split_inclusive('\n') {
        let is_device = old.split_once('=').is_some_and(|(key, _)| key.trim() == "Device");
        if is_device && !is_named {
            is_named = true;
            lines.push(old.replacen(old.trim_end_matches(['\r', '\n']), &line, 1));
        } else {
            lines.push(old.to_owned());
        }
    }
    if !is_named {
        lines.insert(0, line + "\n");
    }
    lines.concat()
}

/// Whether every button of a port is one of a pad. Settings taken on a PC with a keyboard have some of its
/// keys left. A button that is not there is a choice.
fn is_of_a_pad(body: &str) -> bool {
    static BUTTON: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(
            r"^`?(?:Button [NESW]|Pad [NESW]|Shoulder [LR]|Trigger [LR]|Thumb [LR]|(?:Left|Right) [XY][+-]|Back|Start|Guide)`?$",
        )
        .ok()
    });
    static ACTION: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(
            r"^(?:Buttons/(?:A|B|X|Y|Z|Start)|(?:D-Pad|Main Stick|C-Stick)/(?:Up|Down|Left|Right)|Triggers/[LR](?:-Analog)?)$",
        )
        .ok()
    });
    let is =
        |rule: &LazyLock<Option<Regex>>, text: &str| rule.as_ref().is_some_and(|rule| rule.is_match(text));
    let values = || {
        let pairs = body.lines().filter_map(|line| line.split_once('='));
        pairs.map(|(key, value)| (key.trim(), value.trim())).filter(|(key, _)| is(&ACTION, key))
    };
    device_of(body).starts_with("SDL/")
        && values().any(|(key, _)| key == "Buttons/A")
        && values().all(|(_, value)| is(&BUTTON, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::pads::scenarios::{DS4, Played, Step, UNKNOWN, replay};

    #[test]
    fn the_recorded_scenarios_give_the_bytes_of_the_present_editions() {
        replay("gamecube");
    }

    fn real(device: &str) -> String {
        format!("Device = {device}\n{GAMECUBE_BUTTONS}")
    }

    /// As the first version gave them: the cross and Z on the keys of the PC they were taken on.
    fn with_keys(device: &str) -> String {
        real(device)
            .replace("D-Pad/Up = `Pad N`", "D-Pad/Up = `T`")
            .replace("Buttons/Z = Back", "Buttons/Z = `D`")
    }

    fn ports(bodies: &[(u8, String)]) -> String {
        bodies.iter().map(|(player, body)| format!("[GCPad{player}]\n{body}")).collect()
    }

    fn set(bodies: &[(u8, String)], player: u8, device: &str) -> String {
        let text = with_port(&ports(bodies), player, device);
        assert_eq!(with_port(&text, player, device), text, "a second time changes nothing");
        text
    }

    #[test]
    fn keys_of_a_keyboard_give_way_to_the_buttons_of_a_pad() {
        let own = real("SDL/5/X").replace("D-Pad/Up = `Pad N`", "D-Pad/Up = `Right Y+`");
        // From another port, also for the first one.
        let text = set(&[(1, with_keys("SDL/0/A")), (2, own.clone())], 1, "SDL/0/A");
        assert_eq!(ini::body(&text, "GCPad1").unwrap(), own.replace("SDL/5/X", "SDL/0/A"));
        // No port is right.
        let broken: Vec<_> = PORTS.map(|player| (player, with_keys("SDL/7/A"))).collect();
        assert_eq!(ini::body(&set(&broken, 3, "SDL/0/A"), "GCPad3").unwrap(), real("SDL/0/A"));
        let empty = [(1, real("SDL/0/A")), (4, "Device = XInput2/0/Virtual core pointer\n".to_owned())];
        assert_eq!(ini::body(&set(&empty, 4, "SDL/1/A"), "GCPad4").unwrap(), real("SDL/1/A"));
    }

    #[test]
    fn the_players_own_buttons_stay() {
        let own = real("SDL/9/X").replace("D-Pad/Up = `Pad N`", "D-Pad/Up = `Right Y+`");
        let more = own.clone()
            + "Main Stick/Modifier = `Shift`\nC-Stick/Calibration = 1 2\nMain Stick/Dead Zone = 5\n";
        let text = set(&[(1, real("SDL/0/A")), (2, more)], 2, r"SDL/1/A \1 pad");
        let wanted = own.replace("SDL/9/X", r"SDL/1/A \1 pad") + "Main Stick/Dead Zone = 5\n";
        assert_eq!(ini::body(&text, "GCPad2").unwrap(), wanted);
    }

    #[test]
    fn one_pad_never_holds_two_ports() {
        let text = set(&[(1, real("SDL/0/A")), (3, real("SDL/0/A"))], 1, "SDL/0/A");
        assert_eq!(device_of(ini::body(&text, "GCPad1").unwrap()), "SDL/0/A");
        assert!(ini::body(&text, "GCPad3").unwrap().starts_with("Device =\n"));
    }

    #[test]
    fn a_pad_nobody_can_name_changes_nothing() {
        let mut pc = Played::on("gamecube", Os::Linux);
        pc.step(&Step::Set(1, &DS4, 0));
        let before = (pc.text(GAMECUBE), pc.text(WII));
        let said = pc.step(&Step::Set(2, &UNKNOWN, 0));
        assert!(said[0].contains("nobody knows how SDL names"), "{said:?}");
        assert_eq!((pc.text(GAMECUBE), pc.text(WII)), before);
    }
}
