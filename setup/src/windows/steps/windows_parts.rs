//! Parts of Windows that are switched on and off with `dism`, asked in English: the other languages translate
//! its answers.

use std::time::Duration;

use anyhow::{Result, bail};

use crate::{
    command::{command, run},
    windows::win32::shell::system_folder,
};

/// Windows may bring it from its update server.
const LIMIT: Duration = Duration::from_secs(1800);
/// "It goes on at the next restart."
const RESTART_NEEDED: i32 = 3010;
/// `CBS_E_...`, `DISMAPI_E_...`: this Windows has no such part.
const UNKNOWN: [&str; 2] = ["0x800f080c", "0x800f0805"];

fn dism(arguments: &[&str]) -> Result<Option<String>> {
    let mut command = command(&system_folder().join("dism.exe"))?;
    command.args(["/online", "/english"]).args(arguments);
    let answer = run(&mut command, LIMIT, &mut |_| {})?;
    if answer.is_success() || answer.code == Some(RESTART_NEEDED) {
        return Ok(Some(answer.stdout));
    }
    let complaint = answer.complaint();
    if UNKNOWN.iter().any(|code| complaint.to_lowercase().contains(code)) {
        return Ok(None);
    }
    bail!("dism {}: {complaint}", arguments.join(" "))
}

/// `Installed`, `Install Pending`, `Not Present`, `Enabled`, `Enable Pending`, `Disabled`...
fn state_in(answer: &str) -> Option<String> {
    answer.lines().find_map(|line| Some(line.strip_prefix("State :")?.trim().to_owned()))
}

pub fn is_on(state: &str) -> bool {
    // The Python edition noted them in one word.
    let state = state.replace(' ', "");
    ["Installed", "InstallPending", "Enabled", "EnablePending"].contains(&state.as_str())
}

/// `None`: this Windows does not have it.
pub fn capability(name: &str) -> Result<Option<String>> {
    let answer = dism(&["/Get-CapabilityInfo", &format!("/CapabilityName:{name}")])?;
    Ok(answer.and_then(|answer| state_in(&answer)))
}

pub fn add_capability(name: &str) -> Result<()> {
    dism(&["/Add-Capability", &format!("/CapabilityName:{name}"), "/NoRestart", "/Quiet"]).map(drop)
}

pub fn remove_capability(name: &str) -> Result<()> {
    dism(&["/Remove-Capability", &format!("/CapabilityName:{name}"), "/NoRestart", "/Quiet"]).map(drop)
}

/// `None`: this edition does not have it.
pub fn feature(name: &str) -> Result<Option<String>> {
    let answer = dism(&["/Get-FeatureInfo", &format!("/FeatureName:{name}")])?;
    Ok(answer.and_then(|answer| state_in(&answer)))
}

pub fn enable_feature(name: &str) -> Result<()> {
    dism(&["/Enable-Feature", &format!("/FeatureName:{name}"), "/NoRestart", "/Quiet"]).map(drop)
}

pub fn disable_feature(name: &str) -> Result<()> {
    dism(&["/Disable-Feature", &format!("/FeatureName:{name}"), "/NoRestart", "/Quiet"]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_is_the_line_of_that_name() {
        let answer = "Capability Identity : OpenSSH.Server~~~~0.0.1.0\r\nName : OpenSSH.Server\r\nState : Install Pending\r\nDisplay Name : OpenSSH Server\r\n";
        assert_eq!(state_in(answer).as_deref(), Some("Install Pending"));
        assert!(is_on("Install Pending") && is_on("InstallPending") && is_on("Enabled"));
        assert!(!is_on("Not Present") && !is_on("Disabled"));
    }
}
