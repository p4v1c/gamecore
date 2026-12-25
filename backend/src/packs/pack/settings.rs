//! Settings, pads and saves of the emulator.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::one_or_many;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigFolder {
    pub dest: String,
    pub native_dest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Controllers {
    /// 0 to 4.
    pub max_players: u8,
    pub strategy: PadBehaviour,
    /// Order in which the emulators are set up.
    pub order: Option<u32>,
    /// Files under `config.dest`.
    #[serde(default, deserialize_with = "one_or_many")]
    pub target: Vec<String>,
    pub multitap: Option<Multitap>,
    pub pad_type: Option<String>,
    #[serde(default)]
    pub seed_must_not_contain: Vec<SeedPattern>,
}

/// What the seed of an emulator may not hold, for `gamecore check-packs`: a pad of the PC it was taken from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum SeedPattern {
    /// `^` and `$` are those of a line.
    Always(String),
    Unless(SeedException),
}

/// A pattern may not look ahead: here is what may follow it, as it is written in the file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeedException {
    pub pattern: String,
    pub unless_followed_by: Vec<String>,
}

impl SeedPattern {
    pub fn pattern(&self) -> &str {
        match self {
            Self::Always(pattern) | Self::Unless(SeedException { pattern, .. }) => pattern,
        }
    }

    pub fn exceptions(&self) -> &[String] {
        match self {
            Self::Always(_) => &[],
            Self::Unless(found) => &found.unless_followed_by,
        }
    }
}

/// The code that writes the pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadBehaviour {
    /// `packs/pads/retroarch.rs`, for every console of RetroArch.
    Retroarch,
    /// The pack's own, `catalog/<id>/pads.rs`.
    Own,
    /// Older packs of the owner named a family here, and could not set pads up.
    #[serde(
        alias = "guid-rebind",
        alias = "rewrite-device-line",
        alias = "rewrite-player-block",
        alias = "sdl-index-clone",
        alias = "snapshot-or-synth",
        alias = "snapshot-restore"
    )]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Multitap {
    pub section: String,
    pub key: String,
    pub value: String,
    pub off_value: String,
    pub from_player: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsbDevice {
    /// `054c:0268`.
    pub vid_pid: String,
    pub class: UsbClass,
    pub label: Option<String>,
    pub note: String,
    /// Never sent to the interface.
    pub udev_rule: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsbClass {
    Gamepad,
    Adapter,
    Wheel,
    Lightgun,
    Arcade,
}

impl UsbClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gamepad => "gamepad",
            Self::Adapter => "adapter",
            Self::Wheel => "wheel",
            Self::Lightgun => "lightgun",
            Self::Arcade => "arcade",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ProfileSaves {
    Named(NamedSaves),
    Shared(SharedSaves),
    Placed(PlacedSaves),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NamedSaves {
    PerInstance,
    P1,
}

/// `supported` is always `false`: one save for everybody, and why.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedSaves {
    pub supported: bool,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PlacedSaves {
    /// Options that name a folder of saves.
    pub keys: Vec<SaveKey>,
    /// Folders no option names.
    pub dirs: Vec<SaveDir>,
    /// Suffix of an empty save, for an emulator that else reads the first profile's.
    pub empty_save: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveKey {
    /// Relative to `config.dest`, unlike `path`.
    pub config: Option<String>,
    pub path: Option<String>,
    pub section: Option<String>,
    pub key: String,
    /// With `@SAVES@`.
    pub value: Option<String>,
    pub default: Option<String>,
    #[serde(default)]
    pub quote: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveDir {
    pub config: Option<String>,
    pub path: Option<String>,
    /// Its name in the profile's folder.
    #[serde(rename = "as")]
    pub name: Option<String>,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerGame {
    pub supported: bool,
    pub why: Option<String>,
    /// Holds `@GAMEID@`.
    pub path: Option<String>,
    pub format: Option<SettingsFormat>,
    pub key: Option<GameIdKind>,
    pub settings_args: Option<String>,
    pub merge: Option<SettingsMerge>,
    #[serde(default)]
    pub profiles: Vec<GamePreset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingsFormat {
    Ini,
    Yaml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsMerge {
    OwnKeys,
}

/// How a game's identity is found. Spec 02 §1.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameIdKind {
    Ps3,
    Ps4,
    Psp,
    Gcwii,
    Playstation,
    Wiiu,
    Hash,
    Filename,
}

/// Settings a known game needs.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GamePreset {
    pub game_id: String,
    pub label: String,
    pub why: String,
    /// Versions of the emulator, `>=0.0.30`.
    pub emulator: String,
    /// Section, key, value.
    pub settings: BTreeMap<String, Map<String, Value>>,
}
