//! Is somebody holding this pad? Resets the idle timer and wakes the console. Spec 06 §1.5.

use std::collections::HashMap;

use platform::{DeviceId, PadAxis, PadEvent};

/// A quarter of the travel, since the last report and not from the centre: a trigger rests at its end, and a
/// stick that drifts slowly never adds up to a press. In units of SDL.
const STICK_MOVED: u16 = u16::MAX / 4;
const TRIGGER_MOVED: u16 = u16::MAX / 8;

/// Where each axis was when it last spoke.
#[derive(Debug, Default)]
pub struct Activity(HashMap<DeviceId, HashMap<PadAxis, i16>>);

impl Activity {
    pub fn is_somebody_there(&mut self, device: &DeviceId, event: &PadEvent) -> bool {
        match *event {
            PadEvent::Button { is_down, .. } | PadEvent::Unmapped { is_down } => is_down,
            PadEvent::Axis { axis, value } => {
                let limit =
                    if matches!(axis, PadAxis::L2 | PadAxis::R2) { TRIGGER_MOVED } else { STICK_MOVED };
                // The first report only says where the axis is: a pad tells all of them as it connects.
                let axes = self.0.entry(device.clone()).or_default();
                axes.insert(axis, value).is_some_and(|before| value.abs_diff(before) > limit)
            }
            PadEvent::Gone => {
                self.0.remove(device);
                false
            }
            // The raw view is the mapping wizard's.
            PadEvent::Added | PadEvent::Raw(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use platform::{PadButton, RawInput};

    use super::*;

    fn wakes(activity: &mut Activity, event: PadEvent) -> bool {
        activity.is_somebody_there(&DeviceId("sdl1".into()), &event)
    }

    fn stick(value: i16) -> PadEvent {
        PadEvent::Axis { axis: PadAxis::LeftX, value }
    }

    // spec 06 R38
    #[test]
    fn a_hand_is_told_from_a_pad_at_rest() {
        let mut activity = Activity::default();
        assert!(wakes(&mut activity, PadEvent::Button { button: PadButton::Up, is_down: true }));
        assert!(!wakes(&mut activity, PadEvent::Button { button: PadButton::Up, is_down: false }));
        assert!(!wakes(&mut activity, stick(-900)), "only a bearing");
        assert!(!wakes(&mut activity, stick(400)));
        assert!(wakes(&mut activity, stick(30_000)));
        for value in (-32_000..30_000).rev().step_by(3000) {
            assert!(!wakes(&mut activity, stick(value)), "a slow drift");
        }
        let trigger = |value| PadEvent::Axis { axis: PadAxis::L2, value };
        assert!(!wakes(&mut activity, trigger(0)));
        assert!(!wakes(&mut activity, trigger(0)));
        assert!(wakes(&mut activity, trigger(20_000)));
    }

    // spec 06 R37
    #[test]
    fn the_raw_view_is_the_wizard_s_and_an_unknown_pad_still_wakes() {
        let mut activity = Activity::default();
        assert!(!wakes(&mut activity, PadEvent::Raw(RawInput::Button { index: 0, is_down: true })));
        assert!(wakes(&mut activity, PadEvent::Unmapped { is_down: true }));
        assert!(!wakes(&mut activity, PadEvent::Unmapped { is_down: false }));
    }

    #[test]
    fn a_pad_that_comes_back_takes_its_bearings_again() {
        let mut activity = Activity::default();
        wakes(&mut activity, stick(0));
        wakes(&mut activity, PadEvent::Gone);
        assert!(!wakes(&mut activity, stick(30_000)));
    }
}
