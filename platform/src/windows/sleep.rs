//! Windows: sleep. Not written yet: every answer is "unavailable".

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{Error, Result, Sleep, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

#[derive(Default)]
pub struct WindowsSleep;

impl Sleep for WindowsSleep {
    fn model(&self) -> SleepModel {
        SleepModel::None
    }

    fn sweep_budget(&self) -> SweepBudget {
        // Windows leaves about 2 s on a sleep it decides itself.
        SweepBudget {
            exit: Duration::from_millis(800),
            force: Duration::from_millis(300),
            whole: Duration::from_millis(1500),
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
