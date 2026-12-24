//! One tile of the grid: a row of `systems.json` or `apps.json`, on disk and in `GET /systems`. Spec 02 §1.10.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::foundation::SystemId;

/// The order of the fields is the order on disk. What GameCore does not know is kept in `others`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    pub id: SystemId,
    /// `app`, or absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `emulator` or `application`.
    #[serde(default, rename = "type", skip_serializing_if = "String::is_empty")]
    pub type_: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub icon_path: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub args: String,
    /// Relative to the player's folder, or absolute. Absent for an application.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roms_path: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub scan_dirs: bool,
    /// `*.nes`. Empty: every file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ports_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consoles: Option<Vec<TileConsole>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub libretro_systems: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen: Option<TileFullscreen>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub gamepad_trigger: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb: Option<Vec<TileUsb>>,
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileConsole {
    pub id: String,
    pub label: String,
    /// `W:H`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileFullscreen {
    #[serde(default)]
    pub wm_class: Vec<String>,
    #[serde(default = "usual_timeout")]
    pub timeout_s: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileUsb {
    pub vid_pid: String,
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub note: String,
}

impl Tile {
    pub fn is_app(&self) -> bool {
        self.kind.as_deref() == Some("app") || self.type_ == "application"
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

fn usual_timeout() -> u32 {
    45
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_written_again_is_the_same_text() {
        let text = r##"{"id":"nes","type":"emulator","label":"NES","platform":"NES","color":"#c0392b","iconPath":"assets/logos/nes.png","path":"/usr/bin/x","args":"","romsPath":"emu/nes/","extensions":["*.nes"],"libretroSystems":["Nintendo"],"fullscreen":{"wm_class":["x"],"timeout_s":45},"mine":{"a":1}}"##;
        let tile: Tile = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&tile).unwrap(), text);
        assert!(!tile.is_app());
    }
}
