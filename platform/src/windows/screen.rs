//! Windows: the monitor, the idle timers of the active power plan, and the plan itself.

pub mod monitor;
mod plan;

use std::{
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use super::sleep;
use crate::{Error, IdleTimers, PowerPlan, Result, Screen, SleepModel};

/// The name of the timers in the note of the present edition.
const NOTED: &str = "windows_timeouts";
const LOOK_EVERY: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct WindowsScreen;

impl Screen for WindowsScreen {
    fn turn(&self, on: bool) -> Result<()> {
        if on {
            return monitor::light();
        }
        // A Modern Standby PC sleeps as soon as its screen goes off, whatever is held.
        monitor::darken(sleep::model() == SleepModel::ModernStandby)
    }

    fn signal_activity(&self) -> Result<()> {
        monitor::signal_activity()
    }

    fn idle_timers(&self) -> Result<Option<IdleTimers>> {
        let scheme = plan::active()?;
        let mut timers = Map::new();
        for timer in &plan::TIMERS {
            timers.insert(timer.name.to_owned(), plan::read(&scheme, timer)?.into());
        }
        Ok(Some(IdleTimers(json!({ NOTED: timers }))))
    }

    fn never_idle(&self) -> IdleTimers {
        let timers: Map<String, Value> =
            plan::TIMERS.iter().map(|timer| (timer.name.to_owned(), 0.into())).collect();
        IdleTimers(json!({ NOTED: timers }))
    }

    fn set_idle_timers(&self, timers: &IdleTimers) -> Result<()> {
        let values = wanted(timers)?;
        let scheme = plan::active()?;
        for (timer, seconds) in values {
            plan::write(&scheme, timer, seconds)?;
        }
        // What was written counts once the plan is chosen again.
        plan::choose(&scheme)
    }

    fn hold_x_timers(&self) -> Result<()> {
        Ok(())
    }

    fn power_plan(&self) -> Result<Option<String>> {
        plan::active().map(|scheme| Some(plan::name(&scheme)))
    }

    fn choose_power_plan(&self, wanted: &PowerPlan) -> Result<()> {
        match wanted {
            PowerPlan::Saving => plan::choose(&plan::POWER_SAVER),
            PowerPlan::Named(name) => plan::choose(&plan::parse(name)?),
            // Every plan has a name here.
            PowerPlan::Full => Err(Error::Unavailable),
        }
    }

    fn wait_until_lit(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            if monitor::is_any_active() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(LOOK_EVERY);
        }
    }
}

/// Read before the first is written: a damaged note writes nothing.
fn wanted(timers: &IdleTimers) -> Result<Vec<(&'static plan::Timer, u32)>> {
    let values = timers
        .0
        .get(NOTED)
        .and_then(Value::as_object)
        .ok_or_else(|| Error::other("no timer of Windows in the note"))?;
    let known = plan::TIMERS.iter().filter_map(|timer| Some((timer, values.get(timer.name)?)));
    known
        .map(|(timer, value)| {
            let seconds = value.as_u64().and_then(|seconds| u32::try_from(seconds).ok());
            Ok((timer, seconds.ok_or_else(|| Error::other(format!("{}: {value} is no time", timer.name)))?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R25
    #[test]
    fn a_note_gives_back_the_timers_it_names() {
        let note = IdleTimers(json!({NOTED: {"display_ac": 900, "sleep_dc": 0}}));
        let read: Vec<_> =
            wanted(&note).unwrap().into_iter().map(|(timer, value)| (timer.name, value)).collect();
        assert_eq!(read, [("display_ac", 900), ("sleep_dc", 0)]);
        assert!(wanted(&IdleTimers(json!({"previous": "900"}))).is_err());
        assert!(wanted(&IdleTimers(json!({NOTED: {"display_ac": -1}}))).is_err());
    }
}
