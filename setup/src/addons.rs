//! `gamecore-addon`: installs, updates and removes the addons of the home network. Spec 01 §2.7, §4.6.
//!
//! An addon is a folder of the addons repository with two hooks. The repository is fetched as an archive, and
//! the addons run straight from it.

mod offered;
mod registry;
mod repository;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use platform::Os;
use serde_json::{Map, Value, json};

use crate::{
    command::command,
    record::Record,
    settings::Settings,
    system::{Said, Say, SystemSetup},
};
pub use offered::{Offered, offered};
use registry::Registry;

/// The hook contract this command speaks. Raised only when a promise is withdrawn.
const API: u64 = 1;
const HOOK_LIMIT: Duration = Duration::from_secs(900);

pub struct Addons<'a> {
    system: &'a dyn SystemSetup,
    os: Os,
    root: PathBuf,
    data: PathBuf,
    player: String,
    port: String,
    /// `None`: nothing was installed here, and whoever runs this said where GameCore is.
    settings: Option<Settings>,
    registry: Registry,
    repository: repository::Repository,
    say: Say<'a>,
}

impl<'a> Addons<'a> {
    /// The folders come from the caller, else from the install record, and are never guessed: a wrong one
    /// would be written in every addon's service.
    pub fn open(system: &'a dyn SystemSetup, say: Say<'a>) -> Result<Self> {
        let given = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
        let settings = Record::open(&system.state_dir())
            .and_then(|record| Settings::installed(&record, &system.facts()));
        let (root, data) = match (given("GAMECORE_PATH"), given("GAMECORE_DATA"), &settings) {
            (Some(root), Some(data), _) => (root.into(), data.into()),
            (_, _, Ok(Some(settings))) => (settings.root.clone(), settings.data.clone()),
            (_, _, Ok(None)) => {
                bail!("GameCore is not installed on this PC: set GAMECORE_PATH and GAMECORE_DATA")
            }
            (_, _, Err(error)) => bail!("{error:#}: set GAMECORE_PATH and GAMECORE_DATA"),
        };
        let settings = settings.ok().flatten();
        let player = settings.as_ref().map(|settings| settings.player.clone()).or(system.facts().player);
        let port = settings.as_ref().map_or_else(|| "8765".to_owned(), |settings| settings.port.to_string());
        let port = given("GAMECORE_BACKEND_PORT").unwrap_or(port);
        let mut addons = Self::at(system, &root, &data, player.unwrap_or_default(), port, say);
        addons.settings = settings;
        // Before any hook is looked for.
        addons.repository.put_back_what_was_cut()?;
        Ok(addons)
    }

    fn at(
        system: &'a dyn SystemSetup,
        root: &Path,
        data: &Path,
        player: String,
        port: String,
        say: Say<'a>,
    ) -> Self {
        let os = system.facts().os;
        Self {
            system,
            os,
            root: root.to_owned(),
            data: data.to_owned(),
            player,
            port,
            settings: None,
            registry: Registry::new(data),
            repository: repository::Repository::find(os, data),
            say,
        }
    }

    fn line(&self, text: impl Into<String>) {
        (self.say)(Said::Line(text.into()));
    }

    pub fn install(&self, name: &str) -> Result<()> {
        check_name(name)?;
        self.ensure()?;
        self.install_from_repository(name, self.registry.names()?.is_empty(), "Installing")?;
        self.line(format!("'{name}' installed and registered."));
        Ok(())
    }

    fn install_from_repository(&self, name: &str, refresh_python: bool, doing: &str) -> Result<()> {
        let folder = self.repository.addon(name);
        let manifest = folder.join("addon.json");
        if !manifest.is_file() {
            bail!(
                "unknown addon '{name}' (no addons/{name}/addon.json in {})",
                self.repository.path().display()
            );
        }
        let manifest = registry::read_object(&manifest)?.unwrap_or_default();
        check_api(name, manifest.get("api"))?;
        let version = manifest.get("version").and_then(Value::as_str).unwrap_or("?");
        self.line(format!("{doing} '{name}' v{version}"));
        if is_of_the_system(&manifest) && !self.system.is_administrator() {
            bail!("addon '{name}' installs a system service: run this as an administrator");
        }
        let python = self.system.addon_python(&self.data, refresh_python)?;
        self.run_hook(name, "install", python.as_deref())?;
        self.system.addon_was_installed(&self.data)?;
        // Last: an addon whose hook failed is not installed.
        self.registry.add(name, &manifest)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        check_name(name)?;
        if self.has_hook(name, "uninstall") {
            self.run_hook(name, "uninstall", None)?;
        } else {
            (self.say)(Said::Warning(format!("no uninstall hook for '{name}': only its entry goes")));
        }
        self.registry.remove(name)?;
        self.line(format!("'{name}' removed."));
        Ok(())
    }

    /// The archive replaces the whole repository, so every installed addon is installed again, whatever was
    /// named: one left out would run new code without its hook.
    pub fn update(&self, asked: &[String]) -> Result<()> {
        self.update_from(asked, &|say| self.repository.fetch(say))
    }

    fn ensure(&self) -> Result<()> {
        if self.repository.is_there()? { Ok(()) } else { self.fetch(&|say| self.repository.fetch(say)) }
    }

    /// The hooks run in it, and write in it, in the player's account.
    fn fetch(&self, fetch: &dyn Fn(Say) -> Result<()>) -> Result<()> {
        fetch(self.say)?;
        match &self.settings {
            Some(settings) if self.system.is_administrator() => {
                self.system.give_to_player(settings, self.repository.path())
            }
            _ => Ok(()),
        }
    }

    fn update_from(&self, asked: &[String], fetch: &dyn Fn(Say) -> Result<()>) -> Result<()> {
        for name in asked {
            check_name(name)?;
        }
        let mut names = self.registry.names()?;
        if !asked.is_empty() && names.len() > 1 {
            self.line(
                "Note: the whole addons repository is replaced, so every installed addon is reinstalled.",
            );
        }
        if names.is_empty() {
            names = asked.to_vec();
        }
        let replaced = self.stop(&names).and_then(|()| self.fetch(fetch));
        if let Err(cause) = replaced {
            self.line(
                "The new repository is not in place: starting the installed addons again as they were.",
            );
            if let Err(error) = self.install_again(&names, false) {
                (self.say)(Said::Warning(format!("{error:#}")));
            }
            return Err(cause);
        }
        if names.is_empty() {
            self.line("No addon installed: nothing to update.");
            return Ok(());
        }
        self.install_again(&names, true)?;
        self.line("Update done.");
        Ok(())
    }

    /// Nothing can be replaced under a running addon.
    fn stop(&self, names: &[String]) -> Result<()> {
        for name in names.iter().filter(|name| self.has_hook(name, "uninstall")) {
            self.line(format!("Stopping '{name}'"));
            self.run_hook(name, "uninstall", None)?;
        }
        Ok(())
    }

    /// One failure does not leave the next ones stopped.
    fn install_again(&self, names: &[String], refresh_python: bool) -> Result<()> {
        let mut failed = Vec::new();
        for name in names {
            if !self.repository.addon(name).join("addon.json").is_file() {
                (self.say)(Said::Warning(format!("'{name}' is not in the repository any more: left out")));
            } else if let Err(error) = self.install_from_repository(name, refresh_python, "Updating") {
                (self.say)(Said::Warning(format!("{error:#}")));
                failed.push(name.as_str());
            }
        }
        if failed.is_empty() { Ok(()) } else { bail!("not reinstalled: {}", failed.join(", ")) }
    }

    /// `{"available": [addon.json, ...], "installed": {name: entry}}`. Never fails: without a network there is
    /// still what is installed.
    pub fn list(&self) -> Value {
        if let Err(error) = self.ensure() {
            (self.say)(Said::Warning(format!("{error:#}")));
        }
        let mut available = Vec::new();
        for (path, manifest) in self.repository.manifests() {
            match manifest {
                Ok(manifest) => available.push(Value::from(manifest)),
                Err(error) => (self.say)(Said::Warning(format!("{}: {error:#}", path.display()))),
            }
        }
        let installed = self.registry.read().unwrap_or_else(|error| {
            (self.say)(Said::Warning(format!("{error:#}")));
            Map::new()
        });
        json!({"available": available, "installed": installed})
    }

    fn hook_file(&self, name: &str, hook: &str) -> PathBuf {
        let extension = match self.os {
            Os::Linux => "sh",
            Os::Windows => "ps1",
        };
        self.repository.addon(name).join(format!("{hook}.{extension}"))
    }

    fn has_hook(&self, name: &str, hook: &str) -> bool {
        platform::is_addon_name(name) && self.hook_file(name, hook).is_file()
    }

    fn run_hook(&self, name: &str, hook: &str, python: Option<&Path>) -> Result<()> {
        let file = self.hook_file(name, hook);
        let shown = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !file.is_file() {
            bail!("{shown} missing for addon {name}");
        }
        // Made before the hook runs: an addon does not have to know where GameCore keeps its data.
        let own = self.data.join("addons").join(name);
        fs::create_dir_all(&own).with_context(|| own.display().to_string())?;
        let manifest = registry::read_object(&self.repository.addon(name).join("addon.json"))?;
        // Its files and its service are the player's, whoever typed the command.
        let player = self.settings.as_ref().filter(|_| !manifest.is_some_and(|it| is_of_the_system(&it)));
        if let Some(settings) = player
            && self.system.is_administrator()
        {
            self.system.give_to_player(settings, &own)?;
            self.system.open_player_services(settings);
        }
        let mut command = self.hook_command(&file)?;
        command
            .current_dir(self.repository.addon(name))
            .env("USER_NAME", self.system.account(&self.player))
            .env("GAMECORE_PATH", &self.root)
            .env("GAMECORE_DATA", &self.data)
            .env("GAMECORE_ADDON_API", API.to_string())
            .env("ADDON_DATA_DIR", own)
            .env("GAMECORE_BACKEND_PORT", &self.port)
            .env("ADDON_DIR", self.repository.addon(name))
            .env("OFFLINE", if repository::is_offline() { "1" } else { "0" })
            .env("PAYLOAD_DIR", env::var_os("PAYLOAD_DIR").unwrap_or_default());
        if let Some(python) = python {
            command.env("GAMECORE_ADDON_PYTHON", python);
        }
        if let Some(settings) = player {
            command = self.system.as_player(settings, command);
        }
        let answer = self
            .system
            .run(&mut command, HOOK_LIMIT, &mut |line| (self.say)(Said::Line(line.to_owned())))
            .with_context(|| format!("{name}: {shown}"))?;
        match answer.code {
            Some(0) => Ok(()),
            code => bail!(
                "{name}: {shown} failed (exit {})",
                code.map_or("by a signal".to_owned(), |code| code.to_string())
            ),
        }
    }

    fn hook_command(&self, file: &Path) -> Result<Command> {
        match self.os {
            Os::Linux => {
                let mut bash = command(Path::new("/bin/bash"))?;
                bash.arg(file);
                Ok(bash)
            }
            Os::Windows => {
                let windows = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
                let mut shell =
                    command(&Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))?;
                shell
                    .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(file)
                    // That of PowerShell 7 makes this one load the wrong modules.
                    .env_remove("PSModulePath");
                Ok(shell)
            }
        }
    }
}

/// The answer of `list` for a person.
pub fn as_text(list: &Value) -> String {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or("?").to_owned();
    let empty = Map::new();
    let installed = list.get("installed").and_then(Value::as_object).unwrap_or(&empty);
    let available: Vec<_> = list.get("available").and_then(Value::as_array).into_iter().flatten().collect();
    let mut lines = String::new();
    let mut row = |mark: &str, name: &str, kind: &str, rest: &str| {
        lines += &format!("{mark:<11} {name:<16} {kind:<8}  {rest}\n");
    };
    for addon in &available {
        let (name, version) = (text(addon, "name"), text(addon, "version"));
        let mark = match installed.get(&name).map(|entry| text(entry, "version")) {
            None => "available".to_owned(),
            Some(present) if present == version => "installed".to_owned(),
            Some(present) => format!("installed (update: {present} to {version})"),
        };
        row(&mark, &name, &text(addon, "type"), &text(addon, "description"));
    }
    for (name, entry) in
        installed.iter().filter(|(name, _)| !available.iter().any(|addon| text(addon, "name") == **name))
    {
        row("installed", name, &text(entry, "type"), "(not in the repository any more)");
    }
    if lines.is_empty() { "No addons repository and nothing installed.\n".to_owned() } else { lines }
}

/// It brings a service of the system, and not one of the player's account.
fn is_of_the_system(manifest: &Map<String, Value>) -> bool {
    manifest.get("service").and_then(Value::as_str) == Some("system")
}

fn check_name(name: &str) -> Result<()> {
    if platform::is_addon_name(name) { Ok(()) } else { bail!("invalid addon name '{name}'") }
}

fn check_api(name: &str, declared: Option<&Value>) -> Result<()> {
    match declared {
        Some(declared) if declared.as_u64() == Some(API) => Ok(()),
        Some(other) => bail!("addon '{name}' speaks api {other}, this GameCore speaks {API}"),
        None => bail!(
            "addon '{name}' does not declare an api version in addon.json.\n  \
             It may write under GAMECORE_PATH, which an update replaces.\n  \
             To port it: write to ADDON_DATA_DIR (or under GAMECORE_DATA), never to GAMECORE_PATH, then add \
             \"api\": {API} to its addon.json."
        ),
    }
}

#[cfg(test)]
mod tests;
