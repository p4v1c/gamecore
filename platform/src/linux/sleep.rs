//! Linux: sleep. Not written yet: every answer is "unavailable".

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{Error, Result, Sleep, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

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

    fn suspend(&self) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn input_idle(&self) -> Option<Duration> {
        None
    }

    fn events(&self) -> Result<Receiver<SystemEvent>> {
        Err(Error::Unavailable)
    }

    fn allow_wake(&self, _pads: &[WakePad]) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn disconnect_pads(&self, _pads: &[WakePad]) -> Result<usize> {
        Err(Error::Unavailable)
    }

    fn wake_mark(&self) -> WakeMark {
        WakeMark::default()
    }

    fn wake_reason(&self, _since: &WakeMark) -> Option<String> {
        None
    }
}
