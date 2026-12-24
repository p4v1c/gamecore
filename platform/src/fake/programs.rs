//! Every program is a file of the sandbox: what is not there is not installed.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::controls::Controls;
use crate::{Error, Launcher, LauncherError, Os, Places, Programs, Result, SdlVersion};

pub struct FakePrograms {
    controls: Arc<Controls>,
}

impl FakePrograms {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Programs for FakePrograms {
    fn expand(&self, text: &str, places: &Places) -> String {
        let emulators = places.data.join("emulators");
        [
            ("@EMULATORS@", &emulators),
            ("@GAMECORE_DATA@", &places.data),
            ("@GAMECORE_PATH@", &places.root),
            ("@HOME@", &places.home),
        ]
        .iter()
        .fold(text.to_owned(), |text, (token, folder)| text.replace(token, &folder.to_string_lossy()))
    }

    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError> {
        let program = PathBuf::from(self.expand(path, places));
        if self.controls.check("programs").is_err() {
            return Err(LauncherError::NotInstalled);
        }
        let args = args.split_whitespace().map(|word| self.expand(word, places)).collect();
        Ok(Launcher { program, args })
    }

    fn is_launcher_there(&self, _path: &str) -> bool {
        self.controls.check("programs").is_ok()
    }

    fn installed_app(&self, app_ids: &[String]) -> Result<Option<String>> {
        self.controls.check("programs")?;
        match self.controls.system {
            Os::Linux => Ok(app_ids.first().cloned()),
            Os::Windows => Err(Error::Unavailable),
        }
    }

    fn is_being_written(&self, _path: &Path) -> bool {
        false
    }

    fn safe_file_name(&self, name: &str) -> String {
        name.replace(['/', '\\', ':'], "_")
    }

    fn sdl_library(&self, _launcher: &Launcher, _version: SdlVersion) -> Result<Option<PathBuf>> {
        Ok(None)
    }
}
