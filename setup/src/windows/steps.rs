//! What the installer changes on Windows, one file for each step. Spec 11 §1.10.
//!
//! The names are those of the Python edition: they are keys of the install record, and a PC installed by that
//! one is undone by these.

pub mod bluetooth_wake;
pub mod boot_screens;
mod boot_store;
pub mod caddy;
pub mod curtain;
pub mod data_rights;
pub mod defender;
pub mod device_lockdown;
pub mod firewall;
pub mod installed_app;
pub mod kiosk_shell;
mod new_version;
pub mod openssh;
pub mod power_plan;
pub mod session_env;
pub mod session_task;
pub mod sign_in;
pub mod user_profile;
pub mod values;
pub mod wifi_location;
mod windows_parts;

use std::{path::Path, time::Duration};

use anyhow::{Result, bail};
use serde_json::{Map, Value};

use super::win32::{shell::system_folder, token::is_administrator};
use crate::{
    command::{command, run},
    record::Record,
    steps::Common,
    system::{Say, Step},
};

/// In the order they are applied; an uninstall goes the other way.
pub fn all(common: Common) -> Vec<Box<dyn Step>> {
    vec![
        // First, so that it goes last: without it nobody could try an uninstall again from the settings.
        Box::new(installed_app::InstalledApp::default()),
        // Before the files come: it would read each of them.
        Box::new(defender::DefenderOff),
        common.program_files,
        Box::new(new_version::StartNewVersion),
        common.data_folder,
        Box::new(data_rights::DataRights),
        common.bios_folder,
        Box::new(session_env::SessionEnv),
        common.web_password,
        Box::new(caddy::WebAccess),
        Box::new(firewall::Firewall),
        Box::new(openssh::OpenSsh),
        Box::new(power_plan::PowerPlan),
        Box::new(bluetooth_wake::BluetoothWake),
        Box::new(wifi_location::WifiLocation),
        common.emulators,
        common.addons,
        Box::new(sign_in::SignIn),
        Box::new(user_profile::UserProfile),
        Box::new(session_task::SessionTask),
        Box::new(kiosk_shell::KioskShell),
        Box::new(boot_screens::BootScreens),
        // After the three it needs.
        Box::new(curtain::Curtain),
        Box::new(device_lockdown::DeviceLockdown),
        common.media_index,
    ]
}

/// What a step noted. The engine marks a step that replaced nothing with `applied`: that is no value of ours.
fn noted<'a>(record: &'a Record, step: &str) -> Option<&'a Map<String, Value>> {
    record.step(step).filter(|noted| noted.keys().any(|key| key != "applied"))
}

/// For a step nobody wants any more: what it would do, and what it does.
fn plan_back(step: &dyn Step, record: &Record) -> Vec<String> {
    let label = || format!("undo: {}", step.label());
    noted(record, step.name()).map(|_| label()).into_iter().collect()
}

fn take_back(step: &dyn Step, record: &mut Record, say: Say) -> Result<()> {
    if noted(record, step.name()).is_none() {
        return Ok(());
    }
    step.undo(record, say)?;
    record.forget_step(step.name())
}

/// Asked before anything is made to start `program`. After a copy that failed, or that a power cut undid, the
/// Python edition is whole and has none of our programs: what starts it stays as it is.
fn need(program: &Path) -> Result<()> {
    if program.is_file() { Ok(()) } else { bail!("{} is not there: nothing was changed", program.display()) }
}

/// A dry run needs no rights, and Windows tells some things to administrators only.
fn unless_refused<T>(answer: Result<T>, otherwise: T) -> Result<T> {
    if is_administrator() { answer } else { Ok(answer.unwrap_or(otherwise)) }
}

/// A program of Windows itself, by its full path. Its answer, or why it failed.
pub fn tool(name: &str, arguments: &[&str], limit: Duration) -> Result<String> {
    let mut command = command(&system_folder().join(name))?;
    command.args(arguments);
    let answer = run(&mut command, limit, &mut |_| {})?;
    if !answer.is_success() {
        bail!("{name} {}: {}", arguments.join(" "), answer.complaint());
    }
    Ok(answer.stdout)
}

/// For those that answer at once.
const SOON: Duration = Duration::from_secs(60);
