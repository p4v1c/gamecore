//! Starting it. Spec 07 §1.15; 05.

use serde::Deserialize;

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
