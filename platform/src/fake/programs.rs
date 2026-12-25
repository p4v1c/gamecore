//! Every program is a file of the sandbox: what is not there is not installed.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use super::controls::Controls;
use crate::{Answer, Error, Launcher, LauncherError, Os, Places, Programs, Result, SdlVersion, split_words};

pub struct FakePrograms {
    controls: Arc<Controls>,
}

impl FakePrograms {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Programs for FakePrograms {
    fn set_registry_flags(&self, key: &str, name: &str, flags: u64) -> Result<()> {
        self.controls.act("programs", format!("flags {flags} of {key} {name}"))
    }

    fn expand(&self, text: &str, places: &Places) -> String {
        let is_linux = self.controls.system == Os::Linux;
        let app = places.home.join(".var/app").join(places.app_ids.first().map_or("", String::as_str));
        let mut tokens = vec![
            ("@GAMECORE_DATA@", places.data.clone()),
            ("@GAMECORE_PATH@", places.root.clone()),
            ("@HOME@", places.home.clone()),
            ("@EMULATORS@", places.data.join("emulators")),
        ];
        if is_linux && !places.app_ids.is_empty() {
            tokens.push(("@FLATPAK_CONFIG@", app.join("config")));
            tokens.push(("@FLATPAK_DATA@", app.join("data")));
            tokens.push(("@FLATPAK_CACHE@", app.join("cache")));
        }
        tokens
            .iter()
            .fold(text.to_owned(), |text, (token, folder)| text.replace(token, &folder.to_string_lossy()))
    }

    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError> {
        let words =
            split_words(args, self.controls.system == Os::Linux).ok_or(LauncherError::BadArguments)?;
        let program = PathBuf::from(self.expand(path, places));
        // The sandbox is where the emulators of Windows are.
        let is_missing = program.starts_with(&places.data) && !program.is_file();
        if is_missing || !self.is_launcher_there(path) {
            return Err(LauncherError::NotInstalled);
        }
        let app = places.app_ids.first().map_or("", String::as_str);
        let args = words.iter().map(|word| self.expand(&word.replace("@APPID@", app), places)).collect();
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

    fn sdl_library(&self, _launcher: &Launcher, version: SdlVersion) -> Result<Option<PathBuf>> {
        Ok(Some(PathBuf::from("/fake/emulator").join(version.name())))
    }

    /// It succeeds, and changes nothing on the disk.
    fn run_unseen(&self, launcher: &Launcher, _limit: Duration) -> Result<Answer> {
        self.controls
            .act("programs", format!("{} {}", launcher.program.display(), launcher.args.join(" ")))?;
        Ok(Answer { code: Some(0), stdout: String::new(), stderr: String::new() })
    }

    fn running_apps(&self) -> Result<Vec<String>> {
        self.controls.check("programs").map(|()| Vec::new())
    }
}
