//! The screen, the idle timers of the desktop, and power saving. Spec 08 §1.2, §1.3, §5.3.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Result;

/// The timers as this system writes them: an object, which is the backend's note on the disk as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdleTimers(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowerPlan {
    Saving,
    Full,
    /// The one `power_plan` gave.
    Named(String),
}

pub trait Screen: Send + Sync {
    /// Off is what this PC can do without sleeping: a Modern Standby PC stays lit, the interface is black.
    fn turn(&self, on: bool) -> Result<()>;
    /// "Somebody is there". Never a hold: it would outlive a crash.
    fn signal_activity(&self) -> Result<()>;
    /// `None`: there is no desktop with timers of its own here, or not yet.
    fn idle_timers(&self) -> Result<Option<IdleTimers>>;
    /// The value that means "never", to compare and to write.
    fn never_idle(&self) -> IdleTimers;
    fn set_idle_timers(&self, timers: &IdleTimers) -> Result<()>;
    /// Linux: the X server's own timers, which cannot see a game, set to never. Not given back.
    fn hold_x_timers(&self) -> Result<()>;
    /// `None`: the plans here have no name to come back to, `Full` is the way back.
    fn power_plan(&self) -> Result<Option<String>>;
    fn choose_power_plan(&self, plan: &PowerPlan) -> Result<()>;
    /// Waits until a screen is connected and lit. `false`: `limit` passed.
    fn wait_until_lit(&self, limit: Duration) -> bool;
}
