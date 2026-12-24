//! What a console needs of Windows' power settings, in every plan, since the sleep stage goes to another one:
//! the power button sleeps, nothing wakes the PC at night, no password after a sleep, USB pads keep their power.
//! And no Fast Startup, which breaks sleep and Bluetooth after a shutdown.
//!
//! Read through WMI, as `powercfg` answers in the language of the PC; written with `powercfg`.

use std::{path::Path, process::Command, time::Duration};

use anyhow::{Context, Result, bail};

use super::{
    SOON, tool,
    values::{self, Wanted, wanted},
};
use crate::{
    command::{command, run},
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
    windows::win32::wmi,
};

struct Setting {
    name: &'static str,
    group: &'static str,
    id: &'static str,
    /// On mains and on battery.
    value: u32,
}

const SETTINGS: [Setting; 4] = [
    Setting {
        name: "the power button sleeps",
        group: "4f971e89-eebd-4455-a8de-9e59040e7347",
        id: "7648efa3-dd9c-4e3e-b566-50f929386280",
        value: 1,
    },
    Setting {
        name: "no wake timers",
        group: "238c9fa8-0aad-41ed-83f4-97be242c8f20",
        id: "bd3b718a-0680-4d9d-8ab2-e1d2b4ac806d",
        value: 0,
    },
    Setting {
        name: "no password after a sleep",
        group: "fea3413e-7e05-4911-9a71-700331f1c294",
        id: "0e796bdb-100d-47d6-a2d5-f7d2daa51f51",
        value: 0,
    },
    Setting {
        name: "USB devices keep their power",
        group: "2a737441-1930-4402-8d77-b2bebba308a3",
        id: "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
        value: 0,
    },
];
const FAST_STARTUP: [Wanted; 1] =
    [wanted(r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0)];
const PROGRAM: &str = r"bin\gamecore.exe";
const FAST_STARTUP_KEY: &str = "HiberbootEnabled";

/// One setting of one plan, on mains (`AC`) or on battery (`DC`).
#[derive(Debug, PartialEq, Eq)]
struct Place {
    plan: String,
    source: String,
    setting: String,
}

/// `Microsoft:PowerSettingDataIndex\{plan}\AC\{setting}`.
fn place(instance: &str) -> Option<Place> {
    let mut parts = instance.rsplit('\\');
    let setting = parts.next()?;
    let source = parts.next().filter(|source| ["AC", "DC"].contains(source))?;
    let plan = parts.next()?;
    let bare = |id: &str| Some(id.strip_prefix('{')?.strip_suffix('}')?.to_lowercase());
    Some(Place { plan: bare(plan)?, source: source.to_owned(), setting: bare(setting)? })
}

struct Change {
    place: Place,
    setting: &'static Setting,
    before: u32,
}

/// The values that differ, of what Windows stores.
fn changes(stored: impl IntoIterator<Item = (String, u32)>) -> Vec<Change> {
    let change = |(instance, before): (String, u32)| {
        let place = place(&instance)?;
        let setting = SETTINGS.iter().find(|setting| setting.id == place.setting)?;
        (before != setting.value).then_some(Change { place, setting, before })
    };
    stored.into_iter().filter_map(change).collect()
}

fn stored() -> Result<Vec<(String, u32)>> {
    let rows = wmi::rows(
        r"root\cimv2\power",
        "SELECT InstanceID, SettingIndexValue FROM Win32_PowerSettingDataIndex",
    )?;
    Ok(rows
        .iter()
        .filter_map(|row| Some((row.text("InstanceID"), row.number("SettingIndexValue")?.cast_unsigned())))
        .collect())
}

fn write(plan: &str, source: &str, group: &str, setting: &str, value: &str) -> Result<()> {
    let verb = if source == "AC" { "/setacvalueindex" } else { "/setdcvalueindex" };
    tool("powercfg.exe", &[verb, plan, group, setting, value], SOON).map(drop)
}

/// The plan in use reads its values again only then.
fn apply_the_plan_again() -> Result<()> {
    tool("powercfg.exe", &["/setactive", "SCHEME_CURRENT"], SOON).map(drop)
}

pub struct PowerPlan;

impl Step for PowerPlan {
    fn name(&self) -> &'static str {
        "configure-power"
    }

    fn label(&self) -> &'static str {
        "Power settings"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let mut texts: Vec<_> = changes(super::unless_refused(stored(), vec![])?)
            .iter()
            .map(|change| {
                format!(
                    "set in the power settings: {} ({}, plan {})",
                    change.setting.name, change.place.source, change.place.plan
                )
            })
            .collect();
        if !values::plan(&FAST_STARTUP)?.is_empty() {
            texts.push("turn Fast Startup off".to_owned());
        }
        Ok(texts)
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let changes = changes(stored()?);
        for Change { place, setting, before } in &changes {
            let key = format!("{}|{}|{}|{}", place.plan, place.source, setting.group, setting.id);
            record.note(self.name(), &key, *before)?;
            write(&place.plan, &place.source, setting.group, setting.id, &setting.value.to_string())?;
        }
        if !changes.is_empty() {
            apply_the_plan_again()?;
        }
        // Under a key of its own in the record: the Python edition wrote it so.
        if !values::plan(&FAST_STARTUP)?.is_empty() {
            let [fast] = &FAST_STARTUP;
            record.note(self.name(), FAST_STARTUP_KEY, fast.before()?)?;
            fast.write()?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        // First the timers and the plan it held while it ran: it was ended, not closed.
        if let Err(error) = release_power(record) {
            say(Said::Warning(format!(
                "Windows' screen and sleep timers are not put back (Settings > System > Power sets them): {error:#}"
            )));
        }
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        for (key, before) in noted {
            if key == FAST_STARTUP_KEY {
                let [fast] = &FAST_STARTUP;
                fast.put_back(before)?;
            } else if let [plan, source, group, setting] = key.split('|').collect::<Vec<_>>()[..]
                && let Some(before) = before.as_u64()
                && let Err(error) = write(plan, source, group, setting, &before.to_string())
            {
                // A plan somebody deleted since: the others go back all the same.
                say(Said::Warning(format!("{error:#}")));
            }
        }
        apply_the_plan_again()
    }
}

/// Only the server knows which values it replaced.
fn release_power(record: &Record) -> Result<()> {
    let Some(root) = record.setting("CodeRoot").map(Path::new) else { return Ok(()) };
    if !root.join(PROGRAM).is_file() {
        return Ok(());
    }
    let data = record.setting("DataRoot").context("the record does not say where the games are")?;
    let answer = run(&mut releases_power(root, data)?, Duration::from_secs(120), &mut |_| {})?;
    if !answer.is_success() {
        bail!("{}", answer.complaint());
    }
    Ok(())
}

/// Its notes are in the data folder. Without that one it finds none, and says that all is well.
fn releases_power(root: &Path, data: &str) -> Result<Command> {
    let mut command = command(&root.join(PROGRAM))?;
    command.arg("release-power").env("GAMECORE_PATH", root).env("GAMECORE_DATA", data);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

    fn stored(source: &str, setting: &str, value: u32) -> (String, u32) {
        (format!(r"Microsoft:PowerSettingDataIndex\{{{PLAN}}}\{source}\{{{setting}}}"), value)
    }

    // spec 11 R38
    #[test]
    fn the_server_finds_the_notes_of_what_it_took() {
        let (root, data) = (r"C:\Program Files\GameCore", r"D:\Games");
        let asked = releases_power(Path::new(root), data).unwrap();
        let given = |name: &str| asked.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value);
        assert_eq!(given("GAMECORE_PATH"), Some(root.as_ref()));
        assert_eq!(given("GAMECORE_DATA"), Some(data.as_ref()));
    }

    // spec 11 R38
    #[test]
    fn each_plan_and_source_that_differs_is_a_change() {
        let [button, timers, ..] = &SETTINGS;
        let found = changes([
            stored("AC", button.id, 3),
            stored("DC", button.id, 1),
            stored("DC", timers.id, 1),
            stored("AC", "aaaaaaaa-0000-0000-0000-000000000000", 9),
            ("something else".to_owned(), 0),
        ]);
        let found: Vec<_> =
            found.iter().map(|it| (it.place.source.as_str(), it.setting.id, it.before)).collect();
        assert_eq!(found, [("AC", button.id, 3), ("DC", timers.id, 1)]);
        assert_eq!(place(&stored("AC", button.id, 0).0).unwrap().plan, PLAN);
    }
}
