//! A console: GameCore runs as long as the PC is on.

use std::{
    process::ExitCode,
    sync::{Mutex, PoisonError},
    thread,
    time::Instant,
};

use anyhow::Result;

use super::{
    POLL,
    desktop_trip::{self, Trip},
    environment::Environment,
    programs,
};
use crate::windows::win32::signals::Signal;

/// A trip waits on Explorer for seconds: beside the supervisor, and one after the other.
fn travel(trip: impl FnOnce(&Trip) -> Result<bool> + Send + 'static) {
    static ONE: Mutex<()> = Mutex::new(());
    thread::spawn(move || {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = trip(&Trip::real()) {
            log::error!("{error:#}");
        }
    });
}

pub fn run(environment: &Environment, show: &Signal) -> Result<ExitCode> {
    // A trip that was cut, or anything else that changed it, would start the next session on the desktop.
    if let Err(error) = desktop_trip::rearm(&desktop_trip::Real) {
        log::error!("the shell of the console was not put back: {error:#}");
    }
    programs::log_when_ready(environment.port);
    let mut supervisor = programs::supervisor(environment);
    programs::keep_web_access();
    loop {
        if show.heard(POLL) && supervisor.show(Instant::now()) {
            travel(|trip| trip.close());
        }
        if supervisor.tick(Instant::now()) {
            travel(|trip| trip.open());
        }
    }
}
