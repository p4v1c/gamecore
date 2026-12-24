//! A lit screen with a ten-minute idle timer.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::json;

use super::controls::{Controls, lock};
use crate::{IdleTimers, PowerPlan, Result, Screen};

pub struct FakeScreen {
    controls: Arc<Controls>,
    timers: Mutex<IdleTimers>,
    plan: Mutex<String>,
}

impl FakeScreen {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self {
            controls: controls.clone(),
            timers: Mutex::new(IdleTimers(json!({ "display": 600 }))),
            plan: Mutex::new("balanced".to_owned()),
        }
    }
}

impl Screen for FakeScreen {
    fn turn(&self, on: bool) -> Result<()> {
        self.controls.act("screen", if on { "on" } else { "off" })
    }

    fn signal_activity(&self) -> Result<()> {
        self.controls.act("screen", "activity")
    }

    fn idle_timers(&self) -> Result<Option<IdleTimers>> {
        self.controls.check("screen")?;
        Ok(Some(lock(&self.timers).clone()))
    }

    fn never_idle(&self) -> IdleTimers {
        IdleTimers(json!({ "display": 0 }))
    }

    fn set_idle_timers(&self, timers: &IdleTimers) -> Result<()> {
        self.controls.act("screen", format!("idle timers {}", timers.0))?;
        *lock(&self.timers) = timers.clone();
        Ok(())
    }

    fn hold_x_timers(&self) -> Result<()> {
        self.controls.act("screen", "hold X timers")
    }

    fn power_plan(&self) -> Result<Option<String>> {
        self.controls.check("screen")?;
        Ok(Some(lock(&self.plan).clone()))
    }

    fn choose_power_plan(&self, plan: &PowerPlan) -> Result<()> {
        let name = match plan {
            PowerPlan::Saving => "saving",
            PowerPlan::Full => "full",
            PowerPlan::Named(name) => name,
        };
        self.controls.act("screen", format!("power plan {name}"))?;
        *lock(&self.plan) = name.to_owned();
        Ok(())
    }

    fn wait_until_lit(&self, _limit: Duration) -> bool {
        self.controls.check("screen").is_ok()
    }
}
