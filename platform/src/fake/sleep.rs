//! A sleep that ends at once. `POST /api/dev/sleep` and `/api/dev/wake` are the power button;
//! `/api/dev/screen-off` and `/api/dev/screen-on` are those of a Modern Standby PC.

use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::Duration,
};

use super::controls::{Controls, lock};
use crate::{Error, Os, Result, Sleep, SleepHold, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

const QUEUE: usize = 32;

pub struct FakeSleep {
    controls: Arc<Controls>,
    sender: Arc<Mutex<Option<SyncSender<SystemEvent>>>>,
}

impl FakeSleep {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let sender: Arc<Mutex<Option<SyncSender<SystemEvent>>>> = Arc::default();
        let declare = |event, make: fn(&Arc<Controls>) -> SystemEvent| {
            // Weak: the handler lives inside the controls.
            let (sender, controls_of_event) = (sender.clone(), Arc::downgrade(controls));
            controls.on(event, serde_json::Value::Null, move |_| {
                match (&*lock(&sender), controls_of_event.upgrade()) {
                    (Some(sender), Some(controls)) => sender.try_send(make(&controls)).map_err(Error::other),
                    _ => Ok(()),
                }
            });
        };
        declare("sleep", |controls| SystemEvent::GoingToSleep(SleepHold::new(NotedHold(controls.clone()))));
        declare("wake", |_| SystemEvent::Woke);
        declare("screen-off", |_| SystemEvent::ScreenOff);
        declare("screen-on", |_| SystemEvent::ScreenOn);
        Self { controls: controls.clone(), sender }
    }
}

/// Says in the list of calls when the PC was allowed to sleep.
struct NotedHold(Arc<Controls>);

impl Drop for NotedHold {
    fn drop(&mut self) {
        let _ = self.0.act("sleep", "released");
    }
}

impl Sleep for FakeSleep {
    fn model(&self) -> SleepModel {
        SleepModel::Suspend
    }

    fn sweep_budget(&self) -> SweepBudget {
        let whole = match self.controls.system {
            Os::Linux => Duration::from_secs(12),
            Os::Windows => Duration::from_millis(1500),
        };
        SweepBudget { exit: whole / 2, force: whole / 6, whole }
    }

    fn suspend(&self) -> Result<()> {
        self.controls.act("sleep", "suspend")
    }

    fn input_idle(&self) -> Option<Duration> {
        (self.controls.system == Os::Windows).then_some(Duration::from_secs(60))
    }

    fn events(&self) -> Result<Receiver<SystemEvent>> {
        self.controls.check("sleep")?;
        let (sender, receiver) = sync_channel(QUEUE);
        *lock(&self.sender) = Some(sender);
        Ok(receiver)
    }

    fn allow_wake(&self, pads: &[WakePad]) -> Result<()> {
        self.controls.act("sleep", format!("allow {} pads to wake", pads.len()))
    }

    fn disconnect_pads(&self, pads: &[WakePad]) -> Result<usize> {
        self.controls.act("sleep", format!("disconnect {} pads", pads.len()))?;
        Ok(pads.len())
    }

    fn wake_mark(&self) -> WakeMark {
        WakeMark::default()
    }

    fn wake_reason(&self, _since: &WakeMark) -> Option<String> {
        Some("the fake power button".to_owned())
    }
}
