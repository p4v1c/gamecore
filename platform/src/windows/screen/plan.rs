//! The power plans of Windows, through PowrProf.

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree, WIN32_ERROR},
        System::Power::{
            PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex, PowerSetActiveScheme,
            PowerWriteACValueIndex, PowerWriteDCValueIndex,
        },
    },
    core::GUID,
};

use crate::{Error, Result};

pub const POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
const VIDEO: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const VIDEO_IDLE: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
const SLEEP: GUID = GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20);
const SLEEP_IDLE: GUID = GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da);

pub struct Timer {
    pub name: &'static str,
    group: GUID,
    setting: GUID,
    is_on_mains: bool,
}

pub const TIMERS: [Timer; 4] = [
    Timer { name: "display_ac", group: VIDEO, setting: VIDEO_IDLE, is_on_mains: true },
    Timer { name: "display_dc", group: VIDEO, setting: VIDEO_IDLE, is_on_mains: false },
    Timer { name: "sleep_ac", group: SLEEP, setting: SLEEP_IDLE, is_on_mains: true },
    Timer { name: "sleep_dc", group: SLEEP, setting: SLEEP_IDLE, is_on_mains: false },
];

pub fn active() -> Result<GUID> {
    let mut scheme = std::ptr::null_mut();
    // SAFETY: `scheme` receives a pointer that is ours to free.
    let code = unsafe { PowerGetActiveScheme(None, &raw mut scheme) };
    done(code.0, "PowerGetActiveScheme")?;
    // SAFETY: the call succeeded, so the pointer leads to one GUID.
    let copy = unsafe { *scheme };
    // SAFETY: allocated by the call above for us, and not used after this.
    unsafe { LocalFree(Some(HLOCAL(scheme.cast()))) };
    Ok(copy)
}

/// Fails when this PC has no such plan.
pub fn choose(scheme: &GUID) -> Result<()> {
    // SAFETY: `scheme` outlives the call.
    let code = unsafe { PowerSetActiveScheme(None, Some(scheme)) };
    done(code.0, "PowerSetActiveScheme")
}

/// Seconds, 0 for never.
pub fn read(scheme: &GUID, timer: &Timer) -> Result<u32> {
    let mut seconds = 0;
    let (group, setting) = (Some(&raw const timer.group), Some(&raw const timer.setting));
    let code = if timer.is_on_mains {
        // SAFETY: the three GUID and the number outlive the call.
        unsafe { PowerReadACValueIndex(None, Some(scheme), group, setting, &raw mut seconds) }.0
    } else {
        // SAFETY: as above.
        unsafe { PowerReadDCValueIndex(None, Some(scheme), group, setting, &raw mut seconds) }
    };
    done(code, timer.name)?;
    Ok(seconds)
}

pub fn write(scheme: &GUID, timer: &Timer, seconds: u32) -> Result<()> {
    let (group, setting) = (Some(&raw const timer.group), Some(&raw const timer.setting));
    let code = if timer.is_on_mains {
        // SAFETY: the three GUID outlive the call.
        unsafe { PowerWriteACValueIndex(None, scheme, group, setting, seconds) }.0
    } else {
        // SAFETY: as above.
        unsafe { PowerWriteDCValueIndex(None, scheme, group, setting, seconds) }
    };
    done(code, timer.name)
}

/// As the notes of the present edition write it: `381b4222-f694-41f0-9685-ff5bb260df2e`.
pub fn name(scheme: &GUID) -> String {
    format!("{scheme:?}").to_ascii_lowercase()
}

pub fn parse(name: &str) -> Result<GUID> {
    let digits = name.replace('-', "");
    let is_guid = digits.len() == 32 && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    let value = is_guid.then(|| u128::from_str_radix(&digits, 16).ok()).flatten();
    value.map(GUID::from_u128).ok_or_else(|| Error::other(format!("{name:?} is no power plan")))
}

fn done(code: u32, what: &str) -> Result<()> {
    let refused = |error: windows::core::Error| Error::other(format!("{what}: {}", error.message()));
    WIN32_ERROR(code).ok().map_err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R11
    #[test]
    fn a_plan_keeps_its_name() {
        let balanced = "381b4222-f694-41f0-9685-ff5bb260df2e";
        assert_eq!(name(&parse(balanced).unwrap()), balanced);
        assert!(parse("balanced").is_err());
        assert!(parse("").is_err());
    }
}
