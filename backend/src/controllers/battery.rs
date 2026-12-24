//! The batteries of the pads, and the warnings of a low one. Spec 06 §1.6.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use super::PadBattery;
use crate::{App, foundation::Event};

/// The reader refreshes them every 5 s.
const LOOK_EVERY: Duration = Duration::from_secs(10);
/// In percent, the lowest last.
const WARN_AT: [u8; 4] = [25, 15, 10, 5];
/// A level must rise this far above a warning before it can be given again.
const REARM: u8 = 5;

pub async fn watch(app: App) {
    let (mut shown, mut warnings) = (None, Warnings::default());
    loop {
        // Before the first look: at the start no interface listens yet, and a warning would be lost.
        tokio::time::sleep(LOOK_EVERY).await;
        let batteries = super::batteries(&app);
        for (battery, threshold) in warnings.due(&batteries) {
            log::info!("{}: {} % left", battery.label, battery.level);
            let PadBattery { label: name, player, level, .. } = battery.clone();
            app.events.send(&Event::PadBatteryLow { name, player, level, threshold });
        }
        if shown.as_ref() != Some(&batteries) {
            app.events.send(&Event::Pads { controllers: batteries.clone() });
            shown = Some(batteries);
        }
    }
}

/// The warnings each pad has had, by its device.
#[derive(Debug, Default)]
struct Warnings(HashMap<String, HashSet<u8>>);

impl Warnings {
    /// The batteries to warn about now, each with the lowest threshold it has reached.
    fn due<'a>(&mut self, batteries: &'a [PadBattery]) -> Vec<(&'a PadBattery, u8)> {
        self.0.retain(|name, _| batteries.iter().any(|battery| battery.name == *name));
        let mut due = Vec::new();
        for battery in batteries {
            let given = self.0.entry(battery.name.clone()).or_default();
            if battery.charging {
                given.clear();
                continue;
            }
            given.retain(|threshold| battery.level <= threshold + REARM);
            let Some(reached) = WARN_AT.into_iter().rfind(|threshold| battery.level <= *threshold) else {
                continue;
            };
            if !given.contains(&reached) {
                // Those above are passed: one warning at 4 %, not four.
                given.extend(WARN_AT.into_iter().filter(|threshold| *threshold >= reached));
                due.push((battery, reached));
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: u8) -> PadBattery {
        PadBattery { name: "sdl1".into(), label: "Pad".into(), player: Some(1), level, charging: false }
    }

    fn warned(warnings: &mut Warnings, levels: &[u8]) -> Vec<u8> {
        let due = |level: &u8| warnings.due(&[at(*level)]).first().map(|(_, threshold)| *threshold);
        levels.iter().filter_map(due).collect()
    }

    // spec 06 R39
    #[test]
    fn each_warning_is_given_once() {
        let mut warnings = Warnings::default();
        assert_eq!(warned(&mut warnings, &[80, 26, 25, 24, 15, 12, 10, 5, 3, 1]), [25, 15, 10, 5]);
        assert_eq!(warned(&mut Warnings::default(), &[4, 4, 3]), [5], "one, not four");
        assert_eq!(warned(&mut Warnings::default(), &[25, 27, 25, 30, 24]), [25], "no spam around it");
        assert_eq!(warned(&mut Warnings::default(), &[25, 31, 24]), [25, 25]);
    }

    // spec 06 R39
    #[test]
    fn charging_and_leaving_arm_the_warnings_again() {
        let mut warnings = Warnings::default();
        assert_eq!(warned(&mut warnings, &[20]), [25]);
        assert_eq!(warnings.due(&[PadBattery { charging: true, ..at(20) }]), []);
        assert_eq!(warned(&mut warnings, &[20]), [25]);
        assert_eq!(warnings.due(&[]), []);
        assert_eq!(warned(&mut warnings, &[20]), [25]);
    }
}
