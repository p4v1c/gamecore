//! `catalog/<id>/pack.json`, every field. Spec 07 §1.3, §1.15.
//!
//! A pack is data. What differs between the systems is in its `linux` and `windows` blocks, laid over the
//! rest before it is read: a `Pack` is always the one of the running system. An unknown key or an unknown
//! behaviour refuses the pack when it is loaded, never at a launch.

use std::collections::BTreeMap;

use platform::Os;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::foundation::PackId;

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
    /// Older packs, still in the owner's folder, have no blocks: their fields are those of the system they
    /// were written on, and `windows: true` says that it was Windows.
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
            (Some(Value::Bool(is_offered)), _) if system == Os::Windows => {
                if !is_offered {
                    return Ok(None);
                }
            }
            (Some(_), _) => return Err("the block of this system is not an object".to_owned()),
            (None, Some(Value::Object(_))) => return Ok(None),
            (None, _) if system == Os::Windows => return Ok(None),
            (None, _) => {}
        }
        serde_json::from_value(json).map(Some).map_err(|error| error.to_string())
    }

    /// The name of the program on the install page and in sentences.
    pub fn program_name(&self) -> &str {
        self.emulator_name.as_deref().unwrap_or(&self.label)
    }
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

// ---- Installing the program. Spec 07 §1.6.

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "provider", rename_all = "kebab-case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Install {
    // Linux
    Flatpak {
        /// In order of preference.
        app_ids: Vec<String>,
    },
    Pacman {
        packages: Vec<String>,
    },
    /// One file, such as an AppImage.
    GithubAsset {
        repo: String,
        asset: String,
        dest: String,
        magic: String,
        mode: Option<String>,
        version: Option<String>,
        sha256: Option<String>,
    },
    GithubArchive {
        repo: String,
        asset: String,
        asset_pattern: Option<String>,
        dest: String,
        entrypoint: String,
        magic: String,
        #[serde(default)]
        requires: Vec<String>,
        version: Option<String>,
        sha256: Option<String>,
    },
    // Windows
    Github {
        repo: String,
        asset: String,
        version: String,
        sha256: Option<String>,
        #[serde(flatten)]
        program: ProgramFolder,
    },
    Url {
        url: String,
        version: String,
        sha256: String,
        #[serde(flatten)]
        program: ProgramFolder,
    },
    Retroarch {
        core: String,
    },
    Stremio {},
}

/// Where an archive goes under `emulators/`, and what of it stays the player's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProgramFolder {
    pub dir: String,
    /// The program, relative to `dir`.
    pub entry: String,
    /// Created when missing: `portable.txt` a file, `user/` a folder.
    pub portable: Option<String>,
    /// Files of the player an update leaves alone.
    #[serde(default)]
    pub keep: Vec<String>,
    #[serde(default)]
    pub runtimes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sandbox {
    pub filesystem: Vec<String>,
    pub device: Vec<String>,
    pub socket: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemPackages {
    pub pacman: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub git: String,
    pub dest: String,
    pub owner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub unit: String,
    pub scope: Option<String>,
    #[serde(default)]
    pub enable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostAccess {
    pub gamemode: bool,
    pub ptrace: bool,
    pub uinput: bool,
}

/// Asked at install.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretField {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub hidden: bool,
    pub help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackFile {
    pub src: Option<String>,
    pub template: Option<String>,
    pub dest: String,
    pub owner: Option<String>,
    pub mode: Option<String>,
    /// `secrets.KEY` or `!secrets.KEY`.
    pub when: Option<String>,
    #[serde(default)]
    pub if_absent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallStep {
    pub run: String,
    pub label: Option<String>,
    pub timeout_sec: Option<u32>,
    pub when: Option<String>,
}

// ---- Starting it. Spec 07 §1.15; 05.

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PackLaunch {
    pub kind: LaunchKind,
    /// With `kind: program`.
    pub path: Option<String>,
    /// Split as a shell would.
    pub args: String,
    /// With `kind: retroarch`: the core, and its settings under `config.dest`.
    pub core: Option<String>,
    pub config: Option<String>,
    /// Launchers written by older versions, replaced in the grid.
    pub former_args: Vec<String>,
    pub prefer_if_present: Option<PreferredProgram>,
    pub fullscreen: Option<PackFullscreen>,
    /// The program writes when it is asked to close: ask, wait, then kill.
    pub saves_on_close: bool,
    pub late_save: Option<LateSave>,
    pub gamepad_trigger: bool,
    pub as_user: bool,
    pub ready: Option<Ready>,
    pub instances: Instances,
    pub prepare: Vec<Preparation>,
    pub requires: Vec<Requirement>,
    /// A program that is more than one command: its behaviour by name.
    pub session: Option<AppSession>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchKind {
    #[default]
    Program,
    Retroarch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Instances {
    #[default]
    One,
    PerPlayer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppSession {
    Melonds,
    Steam,
    Pc,
    Stremio,
    Browser,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferredProgram {
    pub path: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackFullscreen {
    pub wm_class: Vec<String>,
    pub timeout_sec: Option<u32>,
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Regexes on the emulator's log: a save is held back, then written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LateSave {
    pub log: String,
    pub held: String,
    pub written: String,
}

/// What says that the game draws: exactly one of a log line, a window class, a window title.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Ready {
    pub log: Option<String>,
    #[serde(rename = "match")]
    pub pattern: Option<String>,
    pub wm_class: Vec<String>,
    pub title: Option<String>,
    pub timeout_sec: Option<u32>,
    pub hand_over: Option<HandOver>,
    pub hand_over_sec: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HandOver {
    Black,
    Painted,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Preparation {
    /// Writes the name of a file that exists where the emulator names one that does not.
    PickExistingFile {
        file: String,
        section: String,
        key: String,
        folder: String,
        size: Option<u64>,
    },
    MelondsDsFiles {},
    Rpcs3Recommended {},
    SwitchContent {},
    RegistryFlag {
        key: String,
        value: String,
        bit: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub check: Check,
    /// What the player reads when it is not met.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    StoreClient,
    ProgramPresent,
    Firmware,
}

// ---- Games.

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

// ---- Settings, pads and saves of the emulator.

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
    pub seed_must_not_contain: Vec<String>,
}

/// The code that writes pads for one family of emulators: `packs/pads/<name>.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadBehaviour {
    Retroarch,
    DuckstationPcsx2,
    Dolphin,
    Rpcs3,
    Ryujinx,
    Cemu,
    Azahar,
    Mgba,
    Rmg,
    Snes9x,
    Melonds,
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
    fn an_old_flat_pack_is_the_one_of_its_system() {
        let old = pack(json!({"controllers": {"maxPlayers": 1, "strategy": "snapshot-restore"}}));
        let read = Pack::read(old.clone(), Os::Linux).unwrap().unwrap();
        assert_eq!(read.controllers.unwrap().strategy, PadBehaviour::None);
        assert!(Pack::read(old, Os::Windows).unwrap().is_none());
        assert!(Pack::read(pack(json!({"windows": true})), Os::Windows).unwrap().is_some());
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
