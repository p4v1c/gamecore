//! Where emulators are, and how they are started. Spec 07 §1.3, §1.5, §5; 06 §1.11.

use std::path::{Path, PathBuf};

use crate::Result;

/// The folders the tokens of a pack stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub root: PathBuf,
    pub data: PathBuf,
    pub home: PathBuf,
    /// Flatpak ids of the pack, in its order of preference. Empty for any other program.
    pub app_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherError {
    NotInstalled,
    /// The arguments cannot be split: a quote is not closed.
    BadArguments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdlVersion {
    Sdl2,
    Sdl3,
}

pub trait Programs: Send + Sync {
    /// Replaces `@HOME@ @GAMECORE_PATH@ @GAMECORE_DATA@`, Linux `@FLATPAK_CONFIG@ @FLATPAK_DATA@
    /// @FLATPAK_CACHE@`, Windows `@EMULATORS@`. An unknown token stays as it is.
    fn expand(&self, text: &str, places: &Places) -> String;
    /// The program and arguments of a pack, tokens replaced, `@APPID@` answered on Linux.
    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError>;
    /// Whether a launcher written in the grid would start something: a file, or a name on `PATH`.
    fn is_launcher_there(&self, path: &str) -> bool;
    /// The first of these Flatpak ids that is installed. `Unavailable` on Windows.
    fn installed_app(&self, app_ids: &[String]) -> Result<Option<String>>;
    /// Windows: whether another program still holds the file. Linux: `false`.
    fn is_being_written(&self, path: &Path) -> bool;
    /// A name this system accepts for a file.
    fn safe_file_name(&self, name: &str) -> String;
    /// The SDL an emulator loads: of its Flatpak or that runtime's, or the DLL in its folder. `None`: it has
    /// none, and the answer of another library must never be given instead.
    fn sdl_library(&self, launcher: &Launcher, version: SdlVersion) -> Result<Option<PathBuf>>;
}
