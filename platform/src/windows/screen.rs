//! Windows: screen. Not written yet: every answer is "unavailable".

use std::time::Duration;

use crate::{Error, IdleTimers, PowerPlan, Result, Screen};

#[derive(Default)]
pub struct WindowsScreen;

impl Screen for WindowsScreen {
    fn turn(&self, _on: bool) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn signal_activity(&self) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn idle_timers(&self) -> Result<Option<IdleTimers>> {
        Err(Error::Unavailable)
    }

    fn never_idle(&self) -> IdleTimers {
        IdleTimers(serde_json::Value::Null)
    }

    fn set_idle_timers(&self, _timers: &IdleTimers) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn hold_x_timers(&self) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn power_plan(&self) -> Result<Option<String>> {
        Err(Error::Unavailable)
    }

    fn choose_power_plan(&self, _plan: &PowerPlan) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn wait_until_lit(&self, _limit: Duration) -> bool {
        false
    }
}
