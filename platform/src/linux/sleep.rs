//! Linux: logind says when the PC sleeps and wakes, whoever asked; BlueZ says who may wake it.

mod bluez;
mod logind;
mod wake_sources;

use std::{path::Path, sync::mpsc::Receiver, time::Duration};

use super::power;
use crate::{Result, Sleep, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

#[derive(Default)]
pub struct LinuxSleep;

impl Sleep for LinuxSleep {
    fn model(&self) -> SleepModel {
        SleepModel::Suspend
    }

    fn sweep_budget(&self) -> SweepBudget {
        // logind waits 15 s, set by our drop-in.
        SweepBudget {
            exit: Duration::from_secs(6),
            force: Duration::from_secs(2),
            whole: Duration::from_secs(12),
        }
    }

    fn announces_suspend(&self) -> bool {
        true
    }

    fn suspend(&self) -> Result<()> {
        power::as_root("suspend")
    }

    fn input_idle(&self) -> Option<Duration> {
        None
    }

    fn events(&self) -> Result<Receiver<SystemEvent>> {
        logind::follow()
    }

    fn allow_wake(&self, pads: &[WakePad]) -> Result<()> {
        bluez::allow_wake(pads)
    }

    fn disconnect_pads(&self, pads: &[WakePad]) -> Result<usize> {
        bluez::disconnect(pads)
    }

    fn wake_mark(&self) -> WakeMark {
        wake_sources::mark(Path::new(wake_sources::FOLDER))
    }

    fn wake_reason(&self, since: &WakeMark) -> Option<String> {
        wake_sources::reason(Path::new(wake_sources::FOLDER), since)
    }
}
