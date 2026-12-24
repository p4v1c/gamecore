//! Windows: programs. Not written yet: every answer is "unavailable".

use std::path::{Path, PathBuf};

use crate::{Error, Launcher, LauncherError, Places, Programs, Result, SdlVersion};

#[derive(Default)]
pub struct WindowsPrograms;

impl Programs for WindowsPrograms {
    fn expand(&self, text: &str, _places: &Places) -> String {
        text.to_owned()
    }

    fn launcher(
        &self,
        _path: &str,
        _args: &str,
        _places: &Places,
    ) -> std::result::Result<Launcher, LauncherError> {
        Err(LauncherError::NotInstalled)
    }

    fn is_launcher_there(&self, _path: &str) -> bool {
        false
    }

    fn installed_app(&self, _app_ids: &[String]) -> Result<Option<String>> {
        Err(Error::Unavailable)
    }

    fn is_being_written(&self, _path: &Path) -> bool {
        false
    }

    fn safe_file_name(&self, name: &str) -> String {
        name.to_owned()
    }

    fn sdl_library(&self, _launcher: &Launcher, _version: SdlVersion) -> Result<Option<PathBuf>> {
        Err(Error::Unavailable)
    }
}
