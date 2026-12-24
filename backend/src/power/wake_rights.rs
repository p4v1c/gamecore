//! The pads may wake the PC, and are the ones switched off before it sleeps. Spec 08 §1.7.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use platform::{Bus, WakePad};

use super::lock;
use crate::{App, controllers};

const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Bluetooth may still be starting.
const TRY_AGAIN: Duration = Duration::from_secs(30);
const LIMIT: Duration = Duration::from_secs(30);

/// When the PC is asked again.
#[derive(Debug, Default)]
pub struct Rights {
    seen: HashSet<(Option<String>, u16, u16)>,
    due: Option<Instant>,
    was_asked: bool,
}

impl Rights {
    /// At the start, for a pad not seen before, after a wake, and after a refusal.
    fn is_due(&mut self, pads: &[WakePad], now: Instant) -> bool {
        let known = self.seen.len();
        self.seen.extend(pads.iter().map(|pad| (pad.address.clone(), pad.vendor, pad.product)));
        let is_new = self.seen.len() > known || !self.was_asked;
        is_new || self.due.is_some_and(|due| now >= due)
    }

    fn answered(&mut self, is_done: bool, now: Instant) {
        self.was_asked = true;
        self.due = (!is_done).then(|| now + TRY_AGAIN);
    }
}

pub async fn watch(app: App) {
    // The owner of a PC says what wakes it: in a bag, nothing must.
    if !app.config.is_console {
        return;
    }
    loop {
        look(&app).await;
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

pub(super) async fn look(app: &App) {
    let pads = pads(app);
    if !lock(&app.power.rights).is_due(&pads, Instant::now()) {
        return;
    }
    let sleep = app.machine.sleep.clone();
    let allowed = app.workers.run("the pads", LIMIT, move || sleep.allow_wake(&pads)).await;
    let is_done = app.power.complaints.hear("which pads may wake the PC", &allowed);
    lock(&app.power.rights).answered(is_done, Instant::now());
}

/// The system may have forgotten them over a sleep.
pub fn ask_again(app: &App) {
    lock(&app.power.rights).was_asked = false;
}

pub fn pads(app: &App) -> Vec<WakePad> {
    let connected = controllers::pads(app).into_iter().map(|pad| pad.device);
    connected
        .map(|pad| WakePad {
            address: pad.address,
            is_wired: pad.bus == Bus::Usb,
            vendor: pad.vendor,
            product: pad.product,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R59
    #[test]
    fn the_pc_is_asked_for_a_new_pad_and_again_after_a_refusal() {
        let pad = WakePad { address: None, is_wired: true, vendor: 1, product: 2 };
        let now = Instant::now();
        let mut rights = Rights::default();
        assert!(rights.is_due(&[], now), "the radio counts without any pad");
        rights.answered(true, now);
        assert!(!rights.is_due(&[], now + TRY_AGAIN));
        assert!(rights.is_due(std::slice::from_ref(&pad), now));
        rights.answered(false, now);
        assert!(!rights.is_due(std::slice::from_ref(&pad), now + LOOK_EVERY));
        assert!(rights.is_due(std::slice::from_ref(&pad), now + TRY_AGAIN));
        rights.answered(true, now);
        assert!(!rights.is_due(&[pad], now + TRY_AGAIN));
        rights.was_asked = false;
        assert!(rights.is_due(&[], now));
    }
}
