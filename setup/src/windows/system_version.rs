//! Which Windows this is.

use anyhow::{Context, Result, bail};

use super::win32::registry;

/// Windows 10 2004: the oldest one Dolphin, Ryujinx and Azahar start on.
const OLDEST: u32 = 19_041;
const KEY: &str = r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion";

pub fn build() -> Result<u32> {
    let text = registry::read(KEY, "CurrentBuildNumber")?;
    text.and_then(|text| text.number()).context("this Windows does not say its version")
}

/// `Core` (Home), `Professional`, `Enterprise`, `IoTEnterpriseS`...
pub fn edition() -> Result<String> {
    Ok(registry::read(KEY, "EditionID")?.and_then(|text| text.text().map(str::to_owned)).unwrap_or_default())
}

/// This program is a 64-bit one: on a 32-bit Windows it does not start at all.
pub fn check(build: u32) -> Result<()> {
    if build < OLDEST {
        bail!("GameCore needs Windows 10 version 2004 (build {OLDEST}) or later; this PC has build {build}");
    }
    Ok(())
}
