//! One tile of the grid: a row of `systems.json` or `apps.json`, on disk and in `GET /systems`. Spec 02 §1.10.

use platform::Os;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{LaunchKind, Pack, PackKind};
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
    #[serde(default)]
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub note: String,
}

impl Tile {
    /// A row of the grid. An optional field with a value nobody expected is left out, not its tile.
    ///
    /// # Errors
    /// It is not an object with a usable id.
    pub(super) fn read(row: &Value) -> serde_json::Result<Self> {
        let whole = serde_json::from_value(row.clone());
        let (Err(_), Some(fields)) = (&whole, row.as_object()) else { return whole };
        let mut read = Map::new();
        read.extend(fields.get_key_value("id").map(|(id, value)| (id.clone(), value.clone())));
        for (name, value) in fields {
            read.insert(name.clone(), value.clone());
            if name != "id"
                && let Err(error) = serde_json::from_value::<Self>(read.clone().into())
                && fields.get("id").is_some_and(Value::is_string)
            {
                log::warn!("tile {}: {name} is left out: {error}", fields["id"]);
                read.shift_remove(name);
            }
        }
        serde_json::from_value(read.into())
    }

    pub fn is_app(&self) -> bool {
        self.kind.as_deref() == Some("app") || self.type_ == "application"
    }

    /// The tile of a pack, by the one builder an install and an update share.
    pub(super) fn of_pack(pack: &Pack, (path, args): (String, String)) -> Self {
        let is_app = pack.kind == PackKind::App;
        let roms = pack.roms.as_ref().filter(|_| !is_app);
        let consoles = roms.map(|roms| &roms.consoles).filter(|consoles| !consoles.is_empty());
        let launch = pack.launch.as_ref();
        let device = |usb: &super::UsbDevice| TileUsb {
            vid_pid: usb.vid_pid.clone(),
            class: usb.class.as_str().to_owned(),
            label: Some(usb.label.clone().unwrap_or_default()),
            note: usb.note.clone(),
        };
        Self {
            id: SystemId::from(&pack.id),
            kind: is_app.then(|| "app".to_owned()),
            type_: if is_app { "application" } else { "emulator" }.to_owned(),
            label: pack.label.clone(),
            platform: pack.platform.clone(),
            color: pack.color.clone(),
            icon_path: icon_path(pack),
            path,
            args,
            roms_path: (!is_app).then(|| {
                let dir = roms.and_then(|roms| roms.dir.clone());
                dir.unwrap_or_else(|| format!("emu/{}", pack.id)) + "/"
            }),
            scan_dirs: roms.is_some_and(|roms| roms.scan_dirs),
            extensions: roms.map(|roms| roms.extensions.clone()),
            ports_only: pack.ports_only,
            consoles: consoles.map(|consoles| consoles.iter().map(TileConsole::from).collect()),
            libretro_systems: (!is_app)
                .then(|| pack.scraper.as_ref().map(|scraper| scraper.libretro.clone()).unwrap_or_default()),
            fullscreen: launch.and_then(|launch| launch.fullscreen.as_ref()).map(|fullscreen| {
                TileFullscreen {
                    wm_class: fullscreen.wm_class.clone(),
                    timeout_s: fullscreen.timeout_sec.unwrap_or_else(usual_timeout),
                    ignore: fullscreen.ignore.clone(),
                }
            }),
            gamepad_trigger: launch.is_some_and(|launch| launch.gamepad_trigger),
            usb: (!pack.usb.is_empty()).then(|| pack.usb.iter().map(device).collect()),
            others: Map::new(),
        }
    }
}

impl From<&super::PackConsole> for TileConsole {
    fn from(console: &super::PackConsole) -> Self {
        Self {
            id: console.id.clone(),
            label: console.label.clone(),
            ratio: console.ratio.clone(),
            extensions: console.extensions.clone(),
        }
    }
}

/// How a tile names the logo of its pack, whatever its format: the route finds the picture again.
pub(super) fn icon_path(pack: &Pack) -> String {
    format!("assets/logos/{}.png", pack.id)
}

impl Pack {
    /// The program and the arguments its tile carries, tokens kept: the owner may change them there.
    pub(super) fn launcher(&self, system: Os) -> (String, String) {
        let Some(launch) = &self.launch else { return Default::default() };
        if launch.kind == LaunchKind::Program {
            return (launch.path.clone().unwrap_or_default(), launch.args.clone());
        }
        let folder = self.config.as_ref().map_or("", |config| &config.dest);
        let settings = launch.config.as_deref().unwrap_or_default();
        let core = launch.core.as_deref().unwrap_or_default();
        let args = format!("--config \"{folder}/{settings}\" --libretro \"{core}\" --fullscreen");
        (retroarch(system).to_owned(), args)
    }
}

pub(super) fn retroarch(system: Os) -> &'static str {
    match system {
        Os::Linux => "/usr/bin/retroarch",
        Os::Windows => "@EMULATORS@/retroarch/retroarch.exe",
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
    use serde_json::json;

    use super::*;

    fn tile(pack: Value) -> Value {
        let pack = Pack::read(pack, Os::Linux).unwrap().unwrap();
        serde_json::to_value(Tile::of_pack(&pack, pack.launcher(Os::Linux))).unwrap()
    }

    // spec 07 R23
    #[test]
    fn a_tile_has_everything_its_pack_says_in_the_order_of_the_file() {
        let console = tile(json!({"id": "ps1", "kind": "emulator", "label": "PS1", "platform": "PS1",
            "color": "#00439c", "roms": {"dir": "emu/psx", "scanDirs": true, "extensions": ["*.cue"],
                "consoles": [{"id": "a", "label": "A", "ratio": "4:3", "extensions": ["*.cue"]},
                    {"id": "b", "label": "B", "extensions": ["*.bin"]}]},
            "scraper": {"libretro": ["Sony"]},
            "launch": {"path": "x", "args": "-f", "gamepadTrigger": true,
                "fullscreen": {"wmClass": ["x"], "ignore": ["y"]}},
            "usb": [{"vidPid": "054c:0268", "class": "adapter", "note": "n", "udevRule": "r"}]}));
        assert_eq!(
            console.to_string(),
            r##"{"id":"ps1","type":"emulator","label":"PS1","platform":"PS1","color":"#00439c","iconPath":"assets/logos/ps1.png","path":"x","args":"-f","romsPath":"emu/psx/","scanDirs":true,"extensions":["*.cue"],"consoles":[{"id":"a","label":"A","ratio":"4:3","extensions":["*.cue"]},{"id":"b","label":"B","extensions":["*.bin"]}],"libretroSystems":["Sony"],"fullscreen":{"wm_class":["x"],"timeout_s":45,"ignore":["y"]},"gamepadTrigger":true,"usb":[{"vidPid":"054c:0268","class":"adapter","label":"","note":"n"}]}"##
        );
        let app = tile(json!({"id": "tube", "kind": "app", "label": "Tube", "platform": "App",
            "color": "#ff0000", "launch": {"path": "x"}}));
        assert_eq!(
            app.to_string(),
            r##"{"id":"tube","kind":"app","type":"application","label":"Tube","platform":"App","color":"#ff0000","iconPath":"assets/logos/tube.png","path":"x","args":""}"##
        );
        let bare =
            tile(json!({"id": "x", "kind": "emulator", "label": "X", "platform": "X", "color": "#00439c",
            "portsOnly": true, "roms": {}}));
        assert_eq!(bare["romsPath"], "emu/x/");
        assert_eq!((&bare["portsOnly"], &bare["libretroSystems"]), (&json!(true), &json!([])));
    }

    #[test]
    fn an_odd_field_does_not_cost_the_tile() {
        let plain = json!({"id": "mine", "label": "Mine", "path": "/bin/x", "args": "-f", "note": [1]});
        for (name, odd) in [
            ("args", json!(null)),
            ("label", json!(null)),
            ("fullscreen", json!(false)),
            ("fullscreen", json!({"wm_class": ["x"], "timeout_s": 45.5})),
            ("consoles", json!({})),
            ("usb", json!([{"note": "x"}])),
        ] {
            let (mut row, mut without) = (plain.clone(), plain.clone());
            row[name] = odd;
            without.as_object_mut().unwrap().remove(name);
            assert_eq!(Tile::read(&row).unwrap(), Tile::read(&without).unwrap(), "{name}");
        }
        let usb = json!({"id": "mine", "usb": [{"vidPid": "054c:0268", "note": "x"}]});
        assert_eq!(Tile::read(&usb).unwrap().usb.unwrap().len(), 1);
        for wrong in
            [json!({"label": "x"}), json!({"id": 5, "label": null}), json!({"id": "../x"}), json!([])]
        {
            assert!(Tile::read(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_row_written_again_is_the_same_text() {
        let text = r##"{"id":"nes","type":"emulator","label":"NES","platform":"NES","color":"#c0392b","iconPath":"assets/logos/nes.png","path":"/usr/bin/x","args":"","romsPath":"emu/nes/","extensions":["*.nes"],"libretroSystems":["Nintendo"],"fullscreen":{"wm_class":["x"],"timeout_s":45},"mine":{"a":1}}"##;
        let tile: Tile = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&tile).unwrap(), text);
        assert!(!tile.is_app());
    }
}
