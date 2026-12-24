//! The addons somebody chose, by the command of the installed version, in the player's account.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::{
    command::command,
    record::Record,
    release,
    settings::{Choice, Settings},
    system::{Said, Say, Step, SystemSetup},
};

pub struct Addons {
    pub system: Arc<dyn SystemSetup>,
}

impl Step for Addons {
    fn name(&self) -> &'static str {
        "addons"
    }

    fn label(&self) -> &'static str {
        "Addons"
    }

    fn weight(&self) -> u32 {
        6
    }

    fn is_core(&self) -> bool {
        false
    }

    // Any was installed later from the settings page: they are ours too.
    fn is_recorded(&self, record: &Record) -> bool {
        record
            .setting("DataRoot")
            .is_some_and(|data| !installed(data.as_ref()).unwrap_or_default().is_empty())
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        Ok(self.missing(settings)?.iter().map(|name| format!("install the addon {name}")).collect())
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, say: Say) -> Result<()> {
        self.each(settings, "install", &self.missing(settings)?, say)
            .context("GameCore works without it; the settings page installs it too")
    }

    /// Their services and tasks. Their data stays with the player's.
    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let Some(settings) = Settings::installed(record, &self.system.facts())? else { return Ok(()) };
        self.each(&settings, "remove", &installed(&settings.data)?, say)
    }
}

impl Addons {
    fn missing(&self, settings: &Settings) -> Result<Vec<String>> {
        let Choice::These(wanted) = &settings.addons else { bail!("ADDONS takes names, not 'all'") };
        let have = installed(&settings.data)?;
        Ok(wanted.iter().filter(|name| !have.contains(name)).cloned().collect())
    }

    /// One that fails does not keep the others from being asked.
    fn each(&self, settings: &Settings, verb: &str, names: &[String], say: Say) -> Result<()> {
        let mut failed = Vec::new();
        if !names.is_empty() {
            self.system.open_player_services(settings);
        }
        for name in names {
            let program = settings.root.join(release::program(self.system.facts().os, "gamecore-setup"));
            let mut command = command(&program)?;
            command
                .args(["addon", verb, name])
                .env("GAMECORE_PATH", &settings.root)
                .env("GAMECORE_DATA", &settings.data)
                .env("GAMECORE_BACKEND_PORT", settings.port.to_string());
            let mut command = self.system.as_player(settings, command);
            let limit = Duration::from_secs(1200);
            let asked = self.system.run(&mut command, limit, &mut |line| say(Said::Line(line.to_owned())));
            match asked {
                Ok(answer) if answer.is_success() => {}
                Ok(answer) => failed.push(format!("{name}: {}", answer.complaint())),
                Err(error) => failed.push(format!("{name}: {error:#}")),
            }
        }
        if failed.is_empty() { Ok(()) } else { bail!("{}", failed.join("; ")) }
    }
}

fn installed(data: &std::path::Path) -> Result<Vec<String>> {
    let path = data.join("config/addons.json");
    let bytes = match platform::files::read_shared(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        bytes => bytes.with_context(|| path.display().to_string())?,
    };
    let known: Map<String, Value> =
        serde_json::from_slice(&bytes).with_context(|| path.display().to_string())?;
    Ok(known.into_iter().map(|(name, _)| name).filter(|name| platform::is_addon_name(name)).collect())
}
