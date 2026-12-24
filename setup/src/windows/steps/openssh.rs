//! OpenSSH Server, a part of Windows, for the owner to reach a console that shows nothing. Windows may put it in
//! place at the next restart only (seen on 11 Pro: `Install Pending` and no `sshd`): a task of the start-up then
//! runs this step again, and removes itself.

use std::path::Path;

use anyhow::{Context, Result};

use super::{plan_back, take_back, windows_parts};
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
    windows::{
        task_xml::{Account, TaskXml, Trigger},
        win32::{
            services::{self, Start},
            tasks,
            wmi::{self, Row},
        },
    },
};

const SERVICE: &str = "sshd";
const CAPABILITY: &str = "OpenSSH.Server~~~~0.0.1.0";
pub const TASK: &str = r"\GameCore\FinishOpenSsh";
/// `Enabled` of `MSFT_NetFirewallRule`.
const ENABLED: i32 = 1;
const DISABLED: i32 = 2;

pub struct OpenSsh;

/// Windows' own rule lets everybody in, also on public networks. `firewall` has ours.
fn rule_of_windows() -> Result<Option<Row>> {
    let question = "SELECT * FROM MSFT_NetFirewallRule WHERE InstanceID = 'OpenSSH-Server-In-TCP'";
    Ok(wmi::rows(r"root\StandardCimv2", question)?.into_iter().next())
}

fn is_rule_on() -> Result<bool> {
    Ok(rule_of_windows()?.is_some_and(|rule| rule.number("Enabled") == Some(ENABLED)))
}

fn set_rule(state: i32) -> Result<()> {
    rule_of_windows()?.map_or(Ok(()), |rule| rule.set("Enabled", state))
}

fn finish_later(root: &Path) -> Result<()> {
    let program = root.join(r"bin\gamecore-session.exe");
    let task = TaskXml {
        description: "GameCore: start OpenSSH Server once Windows has put it in place",
        account: Account::System,
        // After the interface, which starts from the same disk.
        trigger: Some(Trigger::StartUp { delay: "PT1M" }),
        program: &program,
        arguments: "finish-ssh",
        folder: root,
    };
    tasks::register(TASK, &task.text())
}

impl OpenSsh {
    /// `false`: Windows has it for the next restart.
    fn switch_on(&self, record: &mut Record) -> Result<bool> {
        let Some((start, _)) = services::config(SERVICE)? else { return Ok(false) };
        if start != Start::Automatic {
            record.note(self.name(), "startType", start.name())?;
            services::change(SERVICE, Start::Automatic, None)?;
        }
        if !services::is_running(SERVICE)? {
            services::start(SERVICE)?;
        }
        if is_rule_on()? {
            record.note(self.name(), "windowsRuleEnabled", true)?;
            set_rule(DISABLED)?;
        }
        tasks::delete(TASK)?;
        Ok(true)
    }

    /// What the task of the start-up does. Nothing when SSH was declined since: the task goes with it.
    pub fn finish(&self, record: &mut Record) -> Result<()> {
        self.switch_on(record).map(drop)
    }
}

impl Step for OpenSsh {
    fn name(&self) -> &'static str {
        "install-openssh"
    }

    fn label(&self) -> &'static str {
        "SSH"
    }

    fn weight(&self) -> u32 {
        4
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !settings.ssh {
            return Ok(plan_back(self, record));
        }
        let mut changes = Vec::new();
        match services::config(SERVICE)? {
            None => {
                let state = super::unless_refused(windows_parts::capability(CAPABILITY), None)?;
                if !state.is_some_and(|state| windows_parts::is_on(&state)) {
                    changes.push("install OpenSSH Server, a part of Windows".to_owned());
                }
                changes.push("start OpenSSH Server with Windows".to_owned());
            }
            Some((start, _)) => {
                if start != Start::Automatic || !services::is_running(SERVICE)? {
                    changes.push("start OpenSSH Server with Windows".to_owned());
                }
                if is_rule_on()? {
                    changes.push("close SSH on public networks (the rule of Windows itself)".to_owned());
                }
            }
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        if !settings.ssh {
            return take_back(self, record, say);
        }
        if services::exists(SERVICE)? {
            return self.finish(record);
        }
        let state = windows_parts::capability(CAPABILITY)?.context("this Windows has no OpenSSH Server")?;
        if !windows_parts::is_on(&state) {
            record.note(self.name(), "capability", CAPABILITY)?;
            windows_parts::add_capability(CAPABILITY)?;
        }
        if !self.switch_on(record)? {
            finish_later(&settings.root)?;
            say(Said::Warning("SSH works after the next restart: Windows puts it in place then".to_owned()));
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        tasks::delete(TASK)?;
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        if noted.contains_key("windowsRuleEnabled") {
            set_rule(ENABLED)?;
        }
        if let Some(capability) = noted.get("capability").and_then(|name| name.as_str()) {
            if services::exists(SERVICE)? {
                services::stop(SERVICE, super::SOON)?;
            }
            return windows_parts::remove_capability(capability);
        }
        let before = noted.get("startType").and_then(|name| name.as_str()).and_then(Start::from_name);
        if let Some(before) = before
            && services::exists(SERVICE)?
        {
            services::change(SERVICE, before, None)?;
        }
        Ok(())
    }
}
