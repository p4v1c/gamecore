//! The gestures GameCore keeps for itself: what a player does to leave a game. Pure: the time is given.
//! Spec 06 §1.4.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use platform::{DeviceId, PadButton};

/// Two presses of the guide button this close are a pair.
const PAIR: Duration = Duration::from_secs(1);
/// Closer than that it is one press, told twice by a pad with two devices.
const TOLD_TWICE: Duration = Duration::from_millis(50);
/// Well past a tap, and answered before a second press could still make a pair.
const GUIDE_HELD: Duration = Duration::from_millis(800);
/// Start and Select both serve in games: a tap of both can happen, a full second does not.
const CHORD_HELD: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// Back to the interface. `is_from_game`: a game had the screen at the first of the two presses.
    GuideTwice { is_from_game: bool },
    /// The way out for a pad without a guide button.
    StartSelect,
    /// Discord, or back from it.
    GuideHeld,
}

/// What was on the screen at a press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scene {
    pub is_in_game: bool,
    /// The press wakes the console, and must do nothing else.
    pub is_dark: bool,
}

/// What one pad holds down.
#[derive(Debug, Default)]
struct Hands {
    is_start_down: bool,
    is_select_down: bool,
    guide_end: Option<Instant>,
    chord_end: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Gestures {
    /// The last guide press taken as one. `None`: never, which no moment can stand for.
    last_guide: Option<Instant>,
    /// The first press of a pair, waiting for the second. One for the whole console: two pads can make a
    /// pair, as two people on a sofa reach for "leave" together.
    first: Option<Scene>,
    hands: HashMap<DeviceId, Hands>,
}

impl Gestures {
    /// `scene` is only asked for a press of the guide button.
    pub fn on_button(
        &mut self,
        device: &DeviceId,
        button: PadButton,
        is_down: bool,
        now: Instant,
        scene: impl FnOnce() -> Scene,
    ) -> Option<Gesture> {
        let hands = self.hands.entry(device.clone()).or_default();
        match button {
            PadButton::Guide => {
                hands.guide_end = is_down.then(|| now + GUIDE_HELD);
                return if is_down { self.on_guide(now, scene) } else { None };
            }
            PadButton::Start => hands.is_start_down = is_down,
            PadButton::Select => hands.is_select_down = is_down,
            _ => return None,
        }
        hands.chord_end = (hands.is_start_down && hands.is_select_down).then(|| now + CHORD_HELD);
        None
    }

    fn on_guide(&mut self, now: Instant, scene: impl FnOnce() -> Scene) -> Option<Gesture> {
        let since = self.last_guide.map(|last| now.saturating_duration_since(last));
        if since.is_some_and(|since| since < TOLD_TWICE) {
            return None;
        }
        self.last_guide = Some(now);
        match self.first.take() {
            Some(first) if since.is_some_and(|since| since <= PAIR) => {
                Some(Gesture::GuideTwice { is_from_game: first.is_in_game })
            }
            _ => {
                self.first = Some(scene());
                None
            }
        }
    }

    /// When `ring` must be called next.
    pub fn next_ring(&self) -> Option<Instant> {
        self.hands.values().flat_map(|hands| [hands.guide_end, hands.chord_end]).flatten().min()
    }

    /// The buttons held long enough by now. Each hold answers once.
    pub fn ring(&mut self, now: Instant) -> Vec<Gesture> {
        let mut gestures = Vec::new();
        for hands in self.hands.values_mut() {
            if hands.chord_end.take_if(|end| *end <= now).is_some() {
                gestures.push(Gesture::StartSelect);
            }
            // The second press of a pair has been answered already, and one that wakes opens nothing.
            if hands.guide_end.take_if(|end| *end <= now).is_some()
                && self.first.take_if(|first| !first.is_dark).is_some()
            {
                gestures.push(Gesture::GuideHeld);
            }
        }
        gestures
    }

    pub fn on_gone(&mut self, device: &DeviceId) {
        self.hands.remove(device);
    }
}

#[cfg(test)]
mod tests {
    use PadButton::{Guide, Select, Start};

    use super::*;

    const GAME: Scene = Scene { is_in_game: true, is_dark: false };

    struct Pad {
        gestures: Gestures,
        start: Instant,
        scene: Scene,
        name: &'static str,
    }

    impl Pad {
        fn new() -> Self {
            Self { gestures: Gestures::default(), start: Instant::now(), scene: GAME, name: "sdl1" }
        }

        /// Everything done at this millisecond, holds that end by then included.
        fn at(&mut self, ms: u64, button: PadButton, is_down: bool) -> Vec<Gesture> {
            let now = self.start + Duration::from_millis(ms);
            let mut done = self.wait(ms);
            let device = DeviceId(self.name.to_owned());
            done.extend(self.gestures.on_button(&device, button, is_down, now, || self.scene));
            done
        }

        fn wait(&mut self, ms: u64) -> Vec<Gesture> {
            self.gestures.ring(self.start + Duration::from_millis(ms))
        }

        fn tap(&mut self, ms: u64, button: PadButton) -> Vec<Gesture> {
            let mut done = self.at(ms, button, true);
            done.extend(self.at(ms + 30, button, false));
            done
        }
    }

    const LEAVE: Gesture = Gesture::GuideTwice { is_from_game: true };

    // spec 06 R26, R28
    #[test]
    fn two_presses_within_a_second_leave_and_one_does_nothing() {
        let mut pad = Pad::new();
        assert_eq!(pad.tap(0, Guide), []);
        assert_eq!(pad.wait(5000), []);
        assert_eq!(pad.tap(6000, Guide), [], "too far apart: a first press again");
        assert_eq!(pad.tap(6900, Guide), [LEAVE]);
        assert_eq!(pad.tap(7300, Guide), [], "a pair is spent");
        assert_eq!(pad.tap(7700, Guide), [LEAVE]);
    }

    // spec 06 R27
    #[test]
    fn a_press_told_twice_is_one() {
        let mut pad = Pad::new();
        assert_eq!(pad.at(0, Guide, true), []);
        assert_eq!(pad.at(10, Guide, true), []);
        assert_eq!(pad.at(400, Guide, true), [LEAVE]);
        assert_eq!(pad.at(410, Guide, true), [], "the double of the press that acted");
        assert_eq!(pad.at(900, Guide, true), [], "and it armed nothing");
    }

    // spec 06 R30
    #[test]
    fn a_pair_remembers_the_game_it_began_in() {
        let mut pad = Pad::new();
        pad.tap(0, Guide);
        pad.scene = Scene::default();
        assert_eq!(pad.tap(300, Guide), [LEAVE]);
        assert_eq!(pad.tap(2000, Guide), []);
        assert_eq!(pad.tap(2300, Guide), [Gesture::GuideTwice { is_from_game: false }]);
    }

    #[test]
    fn two_pads_make_a_pair() {
        let mut pad = Pad::new();
        pad.tap(0, Guide);
        pad.name = "sdl2";
        assert_eq!(pad.tap(400, Guide), [LEAVE]);
    }

    // spec 06 R36
    #[test]
    fn a_lone_press_that_is_held_opens_discord() {
        let mut pad = Pad::new();
        pad.at(0, Guide, true);
        assert_eq!(pad.wait(799), []);
        assert_eq!(pad.wait(800), [Gesture::GuideHeld]);
        assert_eq!(pad.wait(3000), [], "once");
        pad.at(3100, Guide, false);

        assert_eq!(pad.tap(5000, Guide), []);
        assert_eq!(pad.at(5300, Guide, true), [LEAVE]);
        assert_eq!(pad.wait(7000), [], "the second press of a pair");
        pad.at(7100, Guide, false);

        pad.scene = Scene { is_in_game: false, is_dark: true };
        pad.at(9000, Guide, true);
        assert_eq!(pad.wait(11_000), [], "it only woke the console");
    }

    // spec 06 R33
    #[test]
    fn start_and_select_must_both_be_held_for_a_second() {
        let mut pad = Pad::new();
        pad.at(0, Start, true);
        assert_eq!(pad.wait(2000), [], "one of them is a button of the game");
        pad.at(2000, Select, true);
        assert_eq!(pad.at(2900, Select, false), [], "let go too early");
        assert_eq!(pad.wait(4000), []);
        pad.at(4000, Select, true);
        assert_eq!(pad.wait(5000), [Gesture::StartSelect]);
        assert_eq!(pad.wait(9000), [], "once for each hold");
        assert_eq!(pad.at(9000, Start, false), []);
        assert_eq!(pad.wait(11_000), []);
    }

    #[test]
    fn the_two_buttons_must_be_on_one_pad_that_stays() {
        let mut pad = Pad::new();
        pad.at(0, Start, true);
        pad.name = "sdl2";
        pad.at(0, Select, true);
        assert_eq!(pad.wait(3000), []);
        pad.at(3000, Start, true);
        pad.gestures.on_gone(&DeviceId("sdl2".into()));
        assert_eq!(pad.wait(5000), []);
        assert_eq!(pad.gestures.next_ring(), None);
    }
}
