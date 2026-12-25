//! Several players: an instance of melonDS each, with two windows, one per screen of the DS. What is written
//! for them is a file; `session.rs` opens the windows.
//!
//! The first instance is also the one that is played alone: what several players change in it is parked, and
//! given back at the next game of one player.

use platform::SdlVersion;

use super::{JOYSTICK, values, with_values};
use crate::{
    controllers::ConnectedPad,
    foundation::errors::Result,
    packs::{
        LaunchPlan, PlanKind, ini,
        pads::{Launch, Settings},
    },
};

const MOST: usize = 4;
/// `Qt::Key_F11`. melonDS hides its menu bar only when it goes full screen by itself.
pub const F11: &str = "16777274";
const PARKED: &str = "melonDS.solo.json";
/// melonDS cannot stretch two screens in one window: a window shows the top one alone, or the other
/// (`ScreenLayout.h`).
const WINDOWS: [(&str, &str); 2] = [("Window0", "4"), ("Window1", "5")];
/// `Screen.h`. Half of the TV has room for a screen in its own shape; in a narrower column it would be tiny,
/// and fills the window.
const OWN_SHAPE: &str = "0";
const AS_THE_WINDOW: &str = "3";
/// What melonDS takes for a key that is not there.
const DEFAULTS: [(&str, &str); 6] = [
    ("JoystickID", "0"),
    ("HK_FullscreenToggle", "-1"),
    ("Enabled", "false"),
    ("ScreenSizing", "0"),
    ("ScreenAspectTop", "0"),
    ("ScreenAspectBot", "0"),
];

/// Section, key, value.
type Option3 = (String, String, String);

/// Who plays: the first four pads, by the number of their player. A hole between two numbers opens no window
/// that nobody drives.
pub fn players<'p>(plan: &LaunchPlan, pads: &'p [ConnectedPad]) -> Vec<&'p ConnectedPad> {
    if plan.kind != PlanKind::Game || plan.rom.is_none() {
        return Vec::new();
    }
    let mut players: Vec<_> = pads.iter().filter(|pad| pad.device.is_pad && pad.player.is_some()).collect();
    players.sort_by_key(|pad| pad.player);
    players.truncate(MOST);
    players
}

pub fn write(settings: &mut Settings<'_>, launch: &Launch<'_>) -> Result<()> {
    let players = players(launch.plan, launch.pads);
    if players.len() < 2 {
        return give_back(settings);
    }
    let target = settings.target()?;
    let Some(text) = settings.read(&target)?.map(str::to_owned) else { return Ok(()) };
    if read_parked(settings)?.is_empty() && !is_shared(&text) {
        let parked: Vec<_> = wanted(0, 0, players.len())
            .into_iter()
            .map(|(header, key, _)| {
                let value = ini::value(&text, &header, &key).unwrap_or(default_of(&key)).to_owned();
                (header, key, value)
            })
            .collect();
        settings.write(PARKED, serde_json::to_string(&parked)?)?;
    }

    let listed = launch.list(SdlVersion::Sdl2);
    let mut new = text.clone();
    for (instance, pad) in players.iter().enumerate() {
        let seen = listed.as_ref().and_then(|pads| crate::controllers::same_pad(pads, &pad.device));
        let index = listed.as_ref().zip(seen).and_then(|(pads, seen)| {
            pads.iter().position(|one| one.path == seen.path && one.guid == seen.guid)
        });
        // Always there: without the section of an instance, melonDS crashes as that one opens a game, and
        // leaves its settings empty.
        new = with_options(&new, wanted(instance, index.unwrap_or(instance), players.len()));
        if instance > 0 {
            let body = joystick(launch, pad, ini::body(&text, JOYSTICK).unwrap_or_default());
            new = ini::set_body(&new, &format!("Instance{instance}.Joystick"), &body);
        }
    }
    settings.write(&target, new)
}

/// The mapping the owner made for that model, else that of player 1 with the buttons of this pad.
fn joystick(launch: &Launch<'_>, pad: &ConnectedPad, base: &str) -> String {
    let kept = launch.kept(pad).ok().flatten();
    if let Some(body) = kept.as_deref().and_then(|block| ini::body(block, JOYSTICK)) {
        return body.to_owned();
    }
    let inputs = launch.inputs(pad).unwrap_or_else(|error| {
        log::warn!("melonds: the buttons of {} are those of player 1: {}", pad.label, error.words());
        None
    });
    with_values(base, &values(inputs.as_ref(), pad.device.counts.hats > 0))
}

fn wanted(instance: usize, joystick: usize, players: usize) -> Vec<Option3> {
    let of = |part: &str, key: &str, value: &str| {
        (format!("Instance{instance}{part}"), key.to_owned(), value.to_owned())
    };
    let shape = if players == 2 { OWN_SHAPE } else { AS_THE_WINDOW };
    let mut options =
        vec![of("", "JoystickID", &joystick.to_string()), of(".Keyboard", "HK_FullscreenToggle", F11)];
    for (window, sizing) in WINDOWS {
        let part = format!(".{window}");
        options.extend(
            [
                ("Enabled", "true"),
                ("ScreenSizing", sizing),
                ("ScreenAspectTop", shape),
                ("ScreenAspectBot", shape),
            ]
            .map(|(key, value)| of(&part, key, value)),
        );
    }
    options
}

fn default_of(key: &str) -> &'static str {
    DEFAULTS.iter().find(|(known, _)| *known == key).map_or("0", |(_, value)| *value)
}

pub fn with_options(text: &str, options: Vec<Option3>) -> String {
    options.into_iter().fold(text.to_owned(), |text, (header, key, value)| {
        ini::set_keys(&text, &header, &[(&key, &value)])
            .unwrap_or_else(|| ini::set_body(&text, &header, &format!("{key} = {value}\n")))
    })
}

/// Whether the first instance is as several players had it. An older version kept what it had elsewhere.
fn is_shared(text: &str) -> bool {
    WINDOWS.iter().all(|(window, sizing)| {
        let header = format!("Instance0.{window}");
        ini::value(text, &header, "Enabled") == Some("true")
            && ini::value(text, &header, "ScreenSizing") == Some(sizing)
    })
}

fn read_parked(settings: &mut Settings<'_>) -> Result<Vec<Option3>> {
    let text = settings.read(PARKED)?.unwrap_or_default();
    Ok(serde_json::from_str(text).unwrap_or_default())
}

/// Gives the first instance what it had before several players. Nothing changes when they did not come.
pub fn give_back(settings: &mut Settings<'_>) -> Result<()> {
    let target = settings.target()?;
    let Some(text) = settings.read(&target)?.map(str::to_owned) else { return Ok(()) };
    let mut parked = read_parked(settings)?;
    if parked.is_empty() {
        if !is_shared(&text) {
            return Ok(());
        }
        let seed = settings.seed(&target)?.unwrap_or_default();
        let first = |(header, key, _): Option3| {
            let value = ini::value(&seed, &header, &key).unwrap_or(default_of(&key)).to_owned();
            (header, key, value)
        };
        parked = wanted(0, 0, 0).into_iter().map(first).collect();
    } else {
        // Empty: there is nothing parked any more.
        settings.write(PARKED, "[]".to_owned())?;
    }
    settings.write(&target, with_options(&text, parked))
}
