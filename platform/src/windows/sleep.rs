//! Windows: S3 sleep, or Modern Standby.

mod events;
mod links;
mod wake_log;
mod wake_rights;

use std::{sync::mpsc::Receiver, time::Duration};

use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, LUID},
    Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    },
    System::{
        Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

use super::screen::monitor;
use crate::{Error, Result, Sleep, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

#[derive(Default)]
pub struct WindowsSleep;

impl Sleep for WindowsSleep {
    fn model(&self) -> SleepModel {
        model()
    }

    fn sweep_budget(&self) -> SweepBudget {
        // Windows leaves about 2 s on a sleep it decides itself.
        SweepBudget {
            exit: Duration::from_millis(800),
            force: Duration::from_millis(300),
            whole: Duration::from_millis(1500),
        }
    }

    fn announces_suspend(&self) -> bool {
        false
    }

    fn suspend(&self) -> Result<()> {
        match model() {
            // SetSuspendState would hibernate such a PC: about 30 s to wake.
            SleepModel::ModernStandby => monitor::let_go(),
            SleepModel::None => Err(Error::Unavailable),
            SleepModel::Suspend => {
                allow_shutdown().map_err(refused)?;
                // SAFETY: three flags: no hibernation, no force, wake events stay.
                if unsafe { SetSuspendState(0, 0, 0) } == 0 {
                    return Err(refused(windows::core::Error::from_thread()));
                }
                Ok(())
            }
        }
    }

    fn input_idle(&self) -> Option<Duration> {
        // One that cannot be read must not stop a sleep that somebody asked for.
        Some(monitor::since_input().unwrap_or(Duration::MAX))
    }

    fn events(&self) -> Result<Receiver<SystemEvent>> {
        events::follow()
    }

    fn allow_wake(&self, pads: &[WakePad]) -> Result<()> {
        wake_rights::allow(pads)
    }

    fn disconnect_pads(&self, pads: &[WakePad]) -> Result<usize> {
        links::disconnect(pads)
    }

    fn wake_mark(&self) -> WakeMark {
        wake_log::mark()
    }

    fn wake_reason(&self, since: &WakeMark) -> Option<String> {
        wake_log::reason(since)
    }
}

pub fn model() -> SleepModel {
    let mut can = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: `can` outlives the call, which fills it.
    if unsafe { GetPwrCapabilities(&raw mut can) } == 0 {
        log::warn!("Windows does not say how this PC sleeps: {}", windows::core::Error::from_thread());
        return SleepModel::None;
    }
    model_of(can.SystemS3 != 0, can.AoAc != 0)
}

/// Some PCs announce both: Modern Standby is then the one that works.
fn model_of(has_s3: bool, is_always_on: bool) -> SleepModel {
    match (is_always_on, has_s3) {
        (true, _) => SleepModel::ModernStandby,
        (false, true) => SleepModel::Suspend,
        (false, false) => SleepModel::None,
    }
}

/// Every account of a console holds this right, switched off.
fn allow_shutdown() -> windows::core::Result<()> {
    let mut token = HANDLE::default();
    // SAFETY: gives a constant that means ourselves.
    let ourselves = unsafe { GetCurrentProcess() };
    // SAFETY: `token` receives a handle closed below.
    unsafe { OpenProcessToken(ourselves, TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &raw mut token) }?;
    let allowed = enable_shutdown(token);
    // SAFETY: opened above, and not used after this.
    let _ = unsafe { CloseHandle(token) };
    allowed
}

fn enable_shutdown(token: HANDLE) -> windows::core::Result<()> {
    let mut luid = LUID::default();
    // SAFETY: a constant name, and `luid` outlives the call.
    unsafe { LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &raw mut luid) }?;
    let right = LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED };
    let wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [right] };
    // SAFETY: the token is open with the right to change it, and `wanted` holds the one entry it announces.
    unsafe { AdjustTokenPrivileges(token, false, Some(&raw const wanted), 0, None, None) }
}

fn refused(error: windows::core::Error) -> Error {
    Error::other(error.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R88, R33; spec 05 R82
    #[test]
    fn a_pc_that_announces_both_uses_modern_standby() {
        assert_eq!(model_of(true, true), SleepModel::ModernStandby);
        assert_eq!(model_of(false, true), SleepModel::ModernStandby);
        assert_eq!(model_of(true, false), SleepModel::Suspend);
        assert_eq!(model_of(false, false), SleepModel::None);
    }
}
