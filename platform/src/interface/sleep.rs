//! The PC going to sleep and waking up, and who may wake it. Spec 08 §1.4 to §1.7, §5.3.

use std::{any::Any, sync::mpsc::Receiver, time::Duration};

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepModel {
    /// Asked by one call that ends after the wake.
    Suspend,
    /// Entered by darkening the screen; any input ends it.
    ModernStandby,
    None,
}

/// How long closing the games may take while the system holds its sleep back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepBudget {
    pub exit: Duration,
    pub force: Duration,
    pub whole: Duration,
}

/// Holds the sleep back. Dropping it lets the PC sleep.
pub struct SleepHold(#[allow(dead_code)] Box<dyn Any + Send>);

impl SleepHold {
    pub fn new(guard: impl Any + Send) -> Self {
        Self(Box::new(guard))
    }
}

/// What happens by itself. Bounded channel: the reader is the power feature alone.
pub enum SystemEvent {
    GoingToSleep(SleepHold),
    Woke,
    ScreenOff,
    ScreenOn,
}

/// A pad as the wake permissions know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakePad {
    /// `aa:bb:cc:dd:ee:ff`.
    pub address: Option<String>,
    pub is_wired: bool,
    pub vendor: u16,
    pub product: u16,
}

/// Where the system's list of wake reasons stood.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WakeMark(pub String);

pub trait Sleep: Send + Sync {
    fn model(&self) -> SleepModel;
    fn sweep_budget(&self) -> SweepBudget;
    /// Whether a sleep we asked for is announced too, and held back until we are done. If not, everything is
    /// done before `suspend`.
    fn announces_suspend(&self) -> bool;
    /// May end only after the wake. Refused: `Err`, and the PC is awake.
    fn suspend(&self) -> Result<()>;
    /// Time since the last input the system saw. `None` on Linux, where none ends a sleep that begins.
    fn input_idle(&self) -> Option<Duration>;
    /// Called once, and again after a fault of the reader: the channel before is then dead.
    fn events(&self) -> Result<Receiver<SystemEvent>>;
    /// Pads may wake the PC; on Linux keyboards and mice may not. `Err`: ask again later.
    fn allow_wake(&self, pads: &[WakePad]) -> Result<()>;
    /// Switches Bluetooth pads off. Gives how many obeyed.
    fn disconnect_pads(&self, pads: &[WakePad]) -> Result<usize>;
    fn wake_mark(&self) -> WakeMark;
    /// For the log only.
    fn wake_reason(&self, since: &WakeMark) -> Option<String>;
}
