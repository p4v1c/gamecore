//! Games.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{one_or_many, yes};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Roms {
    /// `emu/<name>`. `None`: `emu/<id>`.
    pub dir: Option<String>,
    /// A game is a folder.
    #[serde(default)]
    pub scan_dirs: bool,
    #[serde(default = "yes")]
    pub show_extension: bool,
    /// `*.nes`.
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub consoles: Vec<PackConsole>,
    pub source: Option<RomSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackConsole {
    pub id: String,
    pub label: String,
    pub ratio: Option<String>,
    pub extensions: Vec<String>,
}

/// Games that come from another program's library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RomSource {
    Lutris,
    PcStores,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bios {
    pub dir: String,
    #[serde(default)]
    pub files: Vec<BiosFile>,
    pub any_file: Option<AnyBios>,
    pub native_dir: Option<String>,
    pub firmware: Option<Firmware>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiosFile {
    /// Relative to `dir`.
    pub file: String,
    /// Empty: any content.
    #[serde(default, deserialize_with = "one_or_many")]
    pub md5: Vec<String>,
    pub required: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnyBios {
    pub required: bool,
    pub note: String,
    pub min_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Firmware {
    pub label: String,
    pub dir: String,
    pub required: bool,
    pub note: String,
    pub kind: Option<FirmwareKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FirmwareKind {
    Ps3Pup,
    SwitchNca,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalMedia {
    pub format: LocalFormat,
    pub disc_tag: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalFormat {
    Ps3,
    Ps4,
    Psp,
    Gcwii,
    Playstation,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Scraper {
    pub tgdb_id: Option<u32>,
    pub screenscraper: Vec<u32>,
    pub libretro: Vec<String>,
    pub media_alias: Vec<String>,
    pub launchbox: Vec<String>,
    pub steam_store: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Overlay {
    #[serde(default)]
    pub wm_class: BTreeMap<String, Vec<String>>,
    pub asset: Option<String>,
}
