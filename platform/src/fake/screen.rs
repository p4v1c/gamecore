//! A lit screen. A Windows one has the idle timers and the plan of `contract/python/invented_windows.py`; on
//! Linux the desktop has none until `/api/dev/idle-timers` gives it some.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};

use super::controls::{Controls, lock};
use crate::{Error, IdleTimers, Os, PowerPlan, Result, Screen};

const WINDOWS_TIMERS: &str = "windows_timeouts";
const LINUX_TIMER: &str = "previous";

struct State {
    timers: Option<IdleTimers>,
    /// Read, but not written.
    are_timers_locked: bool,
    plan: String,
    is_plan_locked: bool,
    /// How long the PC takes to hear that somebody is there.
    activity_takes: Duration,
}

pub struct FakeScreen {
    controls: Arc<Controls>,
    state: Arc<Mutex<State>>,
}

impl FakeScreen {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let of_windows = json!({WINDOWS_TIMERS:
            {"display_ac": 900, "display_dc": 300, "sleep_ac": 1800, "sleep_dc": 900}});
        let timers = (controls.system == Os::Windows).then_some(IdleTimers(of_windows));
        let state = State {
            timers,
            are_timers_locked: false,
            plan: "balanced".to_owned(),
            is_plan_locked: false,
            activity_takes: Duration::ZERO,
        };
        let state = Arc::new(Mutex::new(state));
        let of_event = state.clone();
        let example = json!({"timers": {LINUX_TIMER: "900"}, "locked": false});
        controls.on("idle-timers", example, move |body| {
            let mut state = lock(&of_event);
            if let Some(timers) = body.get("timers") {
                state.timers = (!timers.is_null()).then(|| IdleTimers(timers.clone()));
            }
            state.are_timers_locked = body["locked"] == true;
            Ok(())
        });
        let of_event = state.clone();
        controls.on("power-plan", json!({"locked": true}), move |body| {
            lock(&of_event).is_plan_locked = body["locked"] == true;
            Ok(())
        });
        let of_event = state.clone();
        controls.on("activity-takes", json!({"ms": 2000}), move |body| {
            lock(&of_event).activity_takes = Duration::from_millis(body["ms"].as_u64().unwrap_or_default());
            Ok(())
        });
        Self { controls: controls.clone(), state }
    }
}

impl Screen for FakeScreen {
    fn turn(&self, on: bool) -> Result<()> {
        self.controls.act("screen", if on { "on" } else { "off" })
    }

    fn signal_activity(&self) -> Result<()> {
        let takes = lock(&self.state).activity_takes;
        std::thread::sleep(takes);
        self.controls.act("screen", "activity")
    }

    fn idle_timers(&self) -> Result<Option<IdleTimers>> {
        self.controls.check("screen")?;
        Ok(lock(&self.state).timers.clone())
    }

    fn never_idle(&self) -> IdleTimers {
        let never: Value = match self.controls.system {
            Os::Linux => json!({LINUX_TIMER: "-1"}),
            Os::Windows => {
                json!({WINDOWS_TIMERS: {"display_ac": 0, "display_dc": 0, "sleep_ac": 0, "sleep_dc": 0}})
            }
        };
        IdleTimers(never)
    }

    fn set_idle_timers(&self, timers: &IdleTimers) -> Result<()> {
        self.controls.act("screen", format!("idle timers {}", timers.0))?;
        let mut state = lock(&self.state);
        if state.are_timers_locked {
            return Err(Error::Denied);
        }
        state.timers = Some(timers.clone());
        Ok(())
    }

    fn hold_x_timers(&self) -> Result<()> {
        match self.controls.system {
            Os::Linux => self.controls.act("screen", "hold X timers"),
            Os::Windows => Ok(()),
        }
    }

    fn power_plan(&self) -> Result<Option<String>> {
        self.controls.check("screen")?;
        Ok((self.controls.system == Os::Windows).then(|| lock(&self.state).plan.clone()))
    }

    fn choose_power_plan(&self, plan: &PowerPlan) -> Result<()> {
        let name = match plan {
            PowerPlan::Saving => "saving",
            PowerPlan::Full => "full",
            PowerPlan::Named(name) => name,
        };
        self.controls.act("screen", format!("power plan {name}"))?;
        let mut state = lock(&self.state);
        if state.is_plan_locked {
            return Err(Error::Denied);
        }
        state.plan = name.to_owned();
        Ok(())
    }

    fn wait_until_lit(&self, _limit: Duration) -> bool {
        self.controls.check("screen").is_ok()
    }
}
