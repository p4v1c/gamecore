//! A PC that refuses to sleep, as the one of the recordings, until `/api/dev/sleep-kind` lets it. It then
//! sleeps until `/api/dev/wake`. `/api/dev/sleep` is the power button; `/api/dev/screen-off` and
//! `/api/dev/screen-on` are what a Modern Standby PC says.

use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::Duration,
};

use serde_json::{Value, json};

use super::controls::{Controls, lock};
use crate::{Error, Os, Result, Sleep, SleepHold, SleepModel, SweepBudget, SystemEvent, WakeMark, WakePad};

const QUEUE: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Refused,
    Suspend,
    ModernStandby,
    None,
}

struct State {
    kind: Kind,
    input_idle: Duration,
    listener: Option<SyncSender<SystemEvent>>,
}

pub struct FakeSleep {
    controls: Arc<Controls>,
    state: Arc<Mutex<State>>,
}

impl FakeSleep {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let state = State { kind: Kind::Refused, input_idle: Duration::from_secs(60), listener: None };
        let state = Arc::new(Mutex::new(state));
        let declare = |event, make: fn(&Arc<Controls>) -> SystemEvent| {
            // Weak: the handler lives inside the controls.
            let (state, controls_of_event) = (state.clone(), Arc::downgrade(controls));
            controls.on(event, Value::Null, move |_| {
                controls_of_event.upgrade().map_or(Ok(()), |controls| send(&state, make(&controls)))
            });
        };
        declare("sleep", |controls| going_to_sleep(controls));
        declare("wake", |_| SystemEvent::Woke);
        declare("screen-off", |_| SystemEvent::ScreenOff);
        declare("screen-on", |_| SystemEvent::ScreenOn);
        let of_event = state.clone();
        controls.on("sleep-kind", json!({"kind": "suspend"}), move |body| {
            lock(&of_event).kind = match body["kind"].as_str() {
                Some("refused") => Kind::Refused,
                Some("suspend") => Kind::Suspend,
                Some("modern-standby") => Kind::ModernStandby,
                Some("none") => Kind::None,
                _ => return Err(Error::other("kind: refused, suspend, modern-standby or none")),
            };
            Ok(())
        });
        let of_event = state.clone();
        controls.on("input-idle", json!({"ms": 0}), move |body| {
            let idle = body["ms"].as_u64().ok_or_else(|| Error::other("ms: how many?"))?;
            lock(&of_event).input_idle = Duration::from_millis(idle);
            Ok(())
        });
        Self { controls: controls.clone(), state }
    }
}

fn send(state: &Mutex<State>, event: SystemEvent) -> Result<()> {
    lock(state).listener.as_ref().map_or(Ok(()), |listener| listener.try_send(event).map_err(Error::other))
}

fn going_to_sleep(controls: &Arc<Controls>) -> SystemEvent {
    SystemEvent::GoingToSleep(SleepHold::new(NotedHold(controls.clone())))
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
        match lock(&self.state).kind {
            Kind::Refused | Kind::Suspend => SleepModel::Suspend,
            Kind::ModernStandby => SleepModel::ModernStandby,
            Kind::None => SleepModel::None,
        }
    }

    fn sweep_budget(&self) -> SweepBudget {
        let whole = match self.controls.system {
            Os::Linux => Duration::from_secs(12),
            Os::Windows => Duration::from_millis(1500),
        };
        SweepBudget { exit: whole / 2, force: whole / 6, whole }
    }

    fn announces_suspend(&self) -> bool {
        self.controls.system == Os::Linux
    }

    fn suspend(&self) -> Result<()> {
        self.controls.act("sleep", "suspend")?;
        let kind = lock(&self.state).kind;
        match kind {
            Kind::Refused | Kind::None => Err(Error::other("the invented PC does not sleep")),
            Kind::Suspend if self.announces_suspend() => send(&self.state, going_to_sleep(&self.controls)),
            Kind::Suspend => Ok(()),
            Kind::ModernStandby => send(&self.state, SystemEvent::ScreenOff),
        }
    }

    fn input_idle(&self) -> Option<Duration> {
        (self.controls.system == Os::Windows).then(|| lock(&self.state).input_idle)
    }

    fn events(&self) -> Result<Receiver<SystemEvent>> {
        self.controls.check("sleep")?;
        let (sender, receiver) = sync_channel(QUEUE);
        lock(&self.state).listener = Some(sender);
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
