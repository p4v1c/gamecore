//! GameCore in Settings > Apps > Installed apps, with its icon, its version and its way out.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::{
    record::Record,
    release,
    settings::Settings,
    system::{Say, Step},
    windows::{
        steps::session_task::session_program,
        win32::registry::{self, Data},
    },
};

const KEY: &str = r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\GameCore";

/// Where the version is read. By default from the release this program came in, which is not copied yet.
#[derive(Default)]
pub struct InstalledApp {
    pub version_of: Option<PathBuf>,
}

impl InstalledApp {
    fn version(&self, root: &Path) -> Result<String> {
        let program = std::env::current_exe().unwrap_or_default();
        let own = program.ancestors().nth(2).map(Path::to_owned);
        for folder in [self.version_of.clone(), own, Some(root.to_owned())].into_iter().flatten() {
            if let Some(version) = release::version_in(&folder)? {
                return Ok(version);
            }
        }
        Ok(String::new())
    }

    fn values(&self, root: &Path) -> Result<[(&'static str, Data); 8]> {
        let text = |text: String| Data::Text(text);
        let shown = root.display();
        Ok([
            ("DisplayName", text("GameCore".to_owned())),
            ("DisplayVersion", text(self.version(root)?.trim_start_matches('v').to_owned())),
            ("DisplayIcon", text(format!(r"{shown}\shell\GameCore.exe,0"))),
            ("Publisher", text("GameCore".to_owned())),
            ("InstallLocation", text(shown.to_string())),
            // It asks first: `gamecore-setup uninstall` never does.
            ("UninstallString", text(format!(r#""{shown}\bin\gamecore-session.exe" uninstall"#))),
            ("NoModify", 1.into()),
            ("NoRepair", 1.into()),
        ])
    }

    fn is_listed(&self, root: &Path) -> Result<bool> {
        for (name, value) in self.values(root)? {
            if registry::read(KEY, name)? != Some(value) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Step for InstalledApp {
    fn name(&self) -> &'static str {
        "register-installed-app"
    }

    fn label(&self) -> &'static str {
        "List of the installed apps"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_undone_last(&self) -> bool {
        true
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        // The Python edition is still there, with a way out of its own: `start-new-version` comes back to this.
        if release::version_in(&settings.root)?.is_some() && !session_program(&settings.root).is_file() {
            return Ok(vec![]);
        }
        let is_listed = self.is_listed(&settings.root)?;
        Ok(if is_listed {
            vec![]
        } else {
            vec!["list GameCore in Settings > Apps > Installed apps".to_owned()]
        })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        record.note(self.name(), "key", true)?;
        for (name, value) in self.values(&settings.root)? {
            registry::write(KEY, name, &value)?;
        }
        Ok(())
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        registry::delete_key(KEY)
    }
}
