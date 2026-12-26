//! Installing the program. Spec 07 §1.6.

use platform::Os;
use serde::Deserialize;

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
}

impl Install {
    pub fn is_for(&self, system: Os) -> bool {
        let is_of_linux = matches!(
            self,
            Self::Flatpak { .. }
                | Self::Pacman { .. }
                | Self::GithubAsset { .. }
                | Self::GithubArchive { .. }
        );
        is_of_linux == (system == Os::Linux)
    }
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostAccess {
    pub gamemode: bool,
    pub uinput: bool,
}
