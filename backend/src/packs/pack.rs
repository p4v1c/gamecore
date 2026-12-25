//! `catalog/<id>/pack.json`, every field. Spec 07 §1.3, §1.15.
//!
//! A pack is data, beside code that is compiled in. What differs between the systems is in its `linux` and `windows` blocks, laid over the
//! rest before it is read: a `Pack` is always the one of the running system. An unknown key or an unknown
//! behaviour refuses the pack when it is loaded, never at a launch.

mod games;
mod install;
mod places;
mod rules;
mod settings;
mod start;

use platform::Os;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::foundation::PackId;

pub use games::*;
pub use install::*;
pub use settings::*;
pub use start::*;

pub(super) use places::{is_inside, is_run_by_the_system};

/// DuckStation's pack of the Windows edition in Python: sector 63 is written at every start and holds no save.
/// These patterns may not look ahead, so the numbers are spelled out.
const FORMER_HELD: &str = r"Writing memory card sector (?!63\b)";
const HELD: &str = r"Writing memory card sector (?:[0-57-9]\d*|6(?:[0-24-9]\d*|3\d+)?)\b";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pack {
    pub id: PackId,
    pub kind: PackKind,
    pub label: String,
    pub platform: String,
    /// `#rrggbb`.
    pub color: String,
    pub emulator_name: Option<String>,
    pub family: Option<String>,
    #[serde(default)]
    pub description: String,
    /// Place in the grid. `None`: last, by id.
    pub order: Option<u32>,
    /// The pack that installs the program and holds its settings.
    pub shares_emulator: Option<PackId>,
    /// The packs that took this one's games over.
    #[serde(default)]
    pub superseded_by: Vec<PackId>,
    /// No emulator here: its tile lists native ports.
    #[serde(default)]
    pub ports_only: bool,

    pub install: Option<Install>,
    pub launch: Option<PackLaunch>,
    pub roms: Option<Roms>,
    pub bios: Option<Bios>,
    pub config: Option<ConfigFolder>,
    pub controllers: Option<Controllers>,
    #[serde(default)]
    pub usb: Vec<UsbDevice>,
    pub local_media: Option<LocalMedia>,
    pub profile_saves: Option<ProfileSaves>,
    pub per_game: Option<PerGame>,
    pub scraper: Option<Scraper>,
    pub overlay: Option<Overlay>,
    /// It has a `hooks.rs`, which `packs::hooks` runs.
    #[serde(default)]
    pub hooks: bool,

    // Only in a pack that came with the release: `packs` refuses them anywhere else.
    pub sandbox: Option<Sandbox>,
    pub packages: Option<SystemPackages>,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub services: Vec<Service>,
    pub host_access: Option<HostAccess>,
    #[serde(default)]
    pub secrets: Vec<SecretField>,
    #[serde(default)]
    pub files: Vec<PackFile>,
    #[serde(default)]
    pub post_install: Vec<InstallStep>,
}

impl Pack {
    /// The pack as `system` sees it. `Ok(None)`: it does not exist there.
    ///
    /// Older packs, still in the owner's folder, have no blocks: their fields are those of the running system.
    pub fn read(mut json: Value, system: Os) -> Result<Option<Self>, String> {
        let fields = json.as_object_mut().ok_or("not an object")?;
        let linux = fields.shift_remove("linux");
        let windows = fields.shift_remove("windows");
        let (own, other) = match system {
            Os::Linux => (linux, windows),
            Os::Windows => (windows, linux),
        };
        match (own, other) {
            (Some(Value::Object(block)), _) => lay_over(fields, block),
            (Some(Value::Bool(false)), _) if system == Os::Windows => return Ok(None),
            (Some(Value::Bool(true)), _) if system == Os::Windows => {}
            (Some(_), _) => return Err("the block of this system is not an object".to_owned()),
            (None, Some(Value::Object(_))) => return Ok(None),
            (None, _) => {}
        }
        let is_retroarch = fields.get("launch").and_then(retroarch_of_the_script);
        if let Some(launch) = is_retroarch {
            fields.insert("launch".to_owned(), launch);
        }
        if let Some(held) = json.pointer_mut("/launch/lateSave/held").filter(|held| *held == FORMER_HELD) {
            *held = HELD.into();
        }
        serde_json::from_value(json).map(Some).map_err(|error| error.to_string())
    }

    /// The name of the program on the install page and in sentences.
    pub fn program_name(&self) -> &str {
        self.emulator_name.as_deref().unwrap_or(&self.label)
    }
}

/// The Python editions start RetroArch through a Python script, which is not there any more. `None`: another
/// launcher.
fn retroarch_of_the_script(launch: &Value) -> Option<Value> {
    let words = platform::split_words(launch.get("args")?.as_str()?, false)?;
    if !words.iter().any(|word| word.ends_with("/gamecore-retroarch-launch.py")) {
        return None;
    }
    let after = |option: &str| words.iter().skip_while(|word| *word != option).nth(1);
    let config = after("--config")?.rsplit('/').next()?;
    let mut launch = launch.clone();
    let fields = launch.as_object_mut()?;
    fields.shift_remove("path");
    fields.shift_remove("args");
    fields.insert("kind".to_owned(), "retroarch".into());
    fields.insert("config".to_owned(), config.into());
    fields.insert("core".to_owned(), after("--core")?.as_str().into());
    Some(launch)
}

/// Objects are merged, anything else is replaced.
fn lay_over(fields: &mut Map<String, Value>, block: Map<String, Value>) {
    for (key, value) in block {
        match (fields.get_mut(&key), value) {
            (Some(Value::Object(below)), Value::Object(above)) => lay_over(below, above),
            (_, value) => {
                fields.insert(key, value);
            }
        }
    }
}

/// `"x"` or `["x", "y"]`.
fn one_or_many<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(from)? {
        OneOrMany::One(text) => vec![text],
        OneOrMany::Many(texts) => texts,
    })
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackKind {
    Emulator,
    App,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn pack(more: Value) -> Value {
        let mut pack = json!({"id": "psp", "kind": "emulator", "label": "PSP", "platform": "PSP",
            "color": "#00439c", "roms": {"extensions": ["*.iso"]}, "launch": {"savesOnClose": true}});
        lay_over(pack.as_object_mut().unwrap(), more.as_object().unwrap().clone());
        pack
    }

    fn both() -> Value {
        pack(json!({
            "linux": {"launch": {"path": "/usr/bin/flatpak", "args": "run @APPID@"},
                "install": {"provider": "flatpak", "appIds": ["org.ppsspp.PPSSPP"]}},
            "windows": {"launch": {"path": "@EMULATORS@/ppsspp/PPSSPPWindows64.exe"},
                "install": {"provider": "github", "repo": "hrydgard/ppsspp", "asset": "x*.zip",
                    "version": "latest", "dir": "ppsspp", "entry": "PPSSPPWindows64.exe"}}}))
    }

    #[test]
    fn the_block_of_the_system_is_laid_over_the_common_fields() {
        let linux = Pack::read(both(), Os::Linux).unwrap().unwrap().launch.unwrap();
        assert_eq!((linux.path.as_deref(), linux.saves_on_close), (Some("/usr/bin/flatpak"), true));
        let windows = Pack::read(both(), Os::Windows).unwrap().unwrap();
        assert!(matches!(windows.install, Some(Install::Github { program, .. }) if program.dir == "ppsspp"));
    }

    #[test]
    fn a_pack_with_one_block_exists_on_that_system_only() {
        let only = pack(json!({"linux": {"launch": {"path": "x"}}}));
        assert!(Pack::read(only.clone(), Os::Linux).unwrap().is_some());
        assert!(Pack::read(only, Os::Windows).unwrap().is_none());
    }

    #[test]
    fn an_old_flat_pack_is_the_one_of_the_running_system() {
        let old = pack(json!({"controllers": {"maxPlayers": 1, "strategy": "snapshot-restore"}}));
        let read = Pack::read(old.clone(), Os::Linux).unwrap().unwrap();
        assert_eq!(read.controllers.unwrap().strategy, PadBehaviour::None);
        assert!(Pack::read(old, Os::Windows).unwrap().is_some());
        assert!(Pack::read(pack(json!({"windows": false})), Os::Windows).unwrap().is_none());
        assert!(Pack::read(pack(json!({"windows": true})), Os::Windows).unwrap().is_some());
    }

    /// The files of the Python editions, which a player may have copied to `config/catalog.d` and changed.
    #[test]
    fn the_packs_of_the_present_editions_are_read() {
        for (system, texts) in [
            (
                Os::Linux,
                [include_str!("pack/present/nes-lin.json"), include_str!("pack/present/ppsspp-lin.json")],
            ),
            (
                Os::Windows,
                [include_str!("pack/present/nes-win.json"), include_str!("pack/present/ppsspp-win.json")],
            ),
        ] {
            for text in texts {
                let pack = Pack::read(serde_json::from_str(text).unwrap(), system).unwrap().unwrap();
                assert_eq!(pack.faults(system), Vec::<String>::new());
                assert_eq!(pack.controllers.unwrap().strategy, PadBehaviour::None);
                assert!(pack.install.is_some() && pack.config.is_some());
                let launch = pack.launch.unwrap();
                if pack.id.as_str() == "nes" {
                    assert_eq!(
                        (launch.kind, launch.config.as_deref()),
                        (LaunchKind::Retroarch, Some("nes.cfg"))
                    );
                    assert!(launch.core.unwrap().contains("mesen_libretro."));
                } else {
                    assert!(launch.path.is_some());
                }
            }
        }
    }

    #[test]
    fn the_late_save_of_an_old_duckstation_pack_is_understood() {
        let late = json!({"log": "x", "held": FORMER_HELD, "written": "y"});
        let old = pack(
            json!({"launch": {"path": "x", "lateSave": late}, "perGame": {"supported": false, "why": "x"}}),
        );
        let read = Pack::read(old, Os::Windows).unwrap().unwrap();
        assert_eq!(read.faults(Os::Windows), Vec::<String>::new());
        let held = regex::Regex::new(&read.launch.unwrap().late_save.unwrap().held).unwrap();
        for sector in 0..1024 {
            let line = format!("Writing memory card sector {sector} of 1024");
            assert_eq!(held.is_match(&line), sector != 63, "{line}");
        }
    }

    #[test]
    fn an_unknown_key_or_behaviour_refuses_the_pack() {
        for more in [
            json!({"colour": "red"}),
            json!({"launch": {"pth": "x"}}),
            json!({"launch": {"prepare": [{"do": "format-the-disk"}]}}),
            json!({"controllers": {"maxPlayers": 1, "strategy": "magic"}}),
            json!({"profileSaves": {"keyz": []}}),
            json!({"install": {"provider": "flatpak", "appIds": [], "x": 1}}),
            json!({"install": {"provider": "github", "repo": "a/b", "asset": "x", "version": "latest",
                "dir": "x", "entry": "x.exe", "x": 1}}),
        ] {
            assert!(Pack::read(pack(more.clone()), Os::Linux).is_err(), "{more}");
        }
    }
}
