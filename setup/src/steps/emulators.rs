//! The emulators and applications somebody chose, by `gamecore emu`, as the settings page does.
//!
//! They come from the internet: one that does not install is a warning with its name, and the others go on.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::gamecore;
use crate::{
    record::Record,
    settings::{Choice, Settings},
    system::{Said, Say, Step, SystemSetup},
};

const ASKED: &str = "asked";
const PREFIX: &str = "[gamecore-emu] ";

pub struct Emulators {
    pub system: Arc<dyn SystemSetup>,
}

/// One line of `gamecore emu list --json`.
#[derive(Debug, Deserialize)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub label: String,
    #[serde(default = "yes")]
    pub offered: bool,
    /// By the player, since: it stays away.
    #[serde(default)]
    removed: bool,
}

fn yes() -> bool {
    true
}

/// Those of the version in `settings.root`.
pub fn catalogue(system: &dyn SystemSetup, settings: &Settings) -> Result<Vec<Row>> {
    let mut command = gamecore(system, settings, &["emu", "list", "--json"])?;
    let answer = system.run(&mut command, Duration::from_secs(120), &mut |_| {})?;
    if !answer.is_success() {
        bail!("{}", answer.complaint());
    }
    serde_json::from_str(&answer.stdout).context("the list of emulators cannot be read")
}

fn wish(settings: &Settings) -> String {
    format!("{}|{}", settings.emulators.text(), settings.apps.text())
}

impl Step for Emulators {
    fn name(&self) -> &'static str {
        "emulators"
    }

    fn label(&self) -> &'static str {
        "Emulators and applications"
    }

    fn weight(&self) -> u32 {
        40
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        if settings.emulators.is_none() && settings.apps.is_none() {
            return Ok(vec![]);
        }
        Ok(vec![format!(
            "install what is missing: emulators ({}), applications ({})",
            settings.emulators.text(),
            settings.apps.text()
        )])
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let is_same_choice = record
            .step(self.name())
            .and_then(|noted| noted.get(ASKED)?.as_str())
            .is_some_and(|asked| asked == wish(settings));
        let ids = self.chosen(settings, is_same_choice, say)?;
        let failures = if ids.is_empty() { BTreeMap::new() } else { self.install(settings, &ids, say)? };
        record.write(self.name(), ASKED, wish(settings).into())?;
        if failures.is_empty() {
            return Ok(());
        }
        // One sentence for each reason: without a network they all fail for the same one.
        let told: Vec<_> =
            failures.iter().map(|(reason, names)| format!("{}: {reason}", names.join(", "))).collect();
        bail!("{}. Try again in GameCore, Settings > Emulators & apps", told.join("; "))
    }

    /// The programs stay with their settings and saves, in the player's folder or in the system's packages.
    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

impl Emulators {
    fn chosen(&self, settings: &Settings, is_same_choice: bool, say: Say) -> Result<Vec<String>> {
        let rows = catalogue(&*self.system, settings)?;
        let mut chosen = Vec::new();
        for (choice, kind) in [(&settings.emulators, "emulator"), (&settings.apps, "app")] {
            let offered = || rows.iter().filter(|row| row.offered);
            let ids: Vec<String> = match choice {
                Choice::All => offered().filter(|row| row.kind == kind).map(|row| row.id.clone()).collect(),
                Choice::These(ids) => ids.clone(),
            };
            for id in ids {
                match offered().find(|row| row.id == id) {
                    None => say(Said::Warning(format!("GameCore has no '{id}' to install on this system"))),
                    Some(row) if is_same_choice && row.removed => {
                        say(Said::Line(format!("{} was removed since, and stays away", row.label)));
                    }
                    Some(_) => chosen.push(id),
                }
            }
        }
        Ok(chosen)
    }

    /// Reason, names of those that failed for it.
    fn install(
        &self,
        settings: &Settings,
        ids: &[String],
        say: Say,
    ) -> Result<BTreeMap<String, Vec<String>>> {
        let arguments: Vec<&str> =
            ["emu", "install"].into_iter().chain(ids.iter().map(String::as_str)).collect();
        let mut command = gamecore(&*self.system, settings, &arguments)?;
        let mut failures = BTreeMap::<String, Vec<String>>::new();
        let mut present = String::new();
        let answer = self.system.run(&mut command, Duration::from_secs(4 * 3600), &mut |line| {
            let line = line.strip_prefix(PREFIX).unwrap_or(line);
            say(Said::Line(line.to_owned()));
            if let Some((label, _)) = line.strip_prefix("installing ").and_then(|rest| rest.rsplit_once(" ("))
            {
                label.clone_into(&mut present);
            } else if let Some((id, reason)) =
                line.strip_prefix("FAILED").and_then(|rest| rest.split_once(": "))
            {
                let name =
                    [present.as_str(), id.trim(), "gamecore emu"].into_iter().find(|name| !name.is_empty());
                failures.entry(reason.to_owned()).or_default().push(name.unwrap_or_default().to_owned());
            }
        })?;
        if !answer.is_success() && failures.is_empty() {
            failures.insert(answer.complaint(), vec!["gamecore emu".to_owned()]);
        }
        Ok(failures)
    }
}
