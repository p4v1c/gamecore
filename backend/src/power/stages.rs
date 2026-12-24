//! The three stages of a console nobody touches, decided from the time and from what the PC does. Nothing here
//! asks the PC for anything. Spec 08 §1.1.

use std::time::{Duration, Instant};

use serde::Serialize;

use super::settings::Settings;

/// The system hears of a press at most this often.
const TELL_EVERY: Duration = Duration::from_secs(2);
/// After such a silence the system may have darkened the TV without a word.
const LONG_SILENCE: Duration = Duration::from_secs(60);
const CLAIM_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Active,
    Screensaver,
    Sleep,
}

/// Who has the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Interface,
    /// A game, or Discord. A suspended game is not on the screen.
    Playing,
    /// The PC goes to sleep, or sleeps.
    Resting,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tick {
    pub settles_timers: bool,
    pub tells_system: bool,
    pub enters: Option<Stage>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Press {
    pub tells_system: bool,
    pub wakes: bool,
    pub lights: bool,
}

pub struct Stages {
    pub stage: Stage,
    /// Windows shows its desktop: nothing is taken, nothing goes dark.
    pub is_on_desktop: bool,
    active_at: Instant,
    pressed_at: Option<Instant>,
    told_at: Option<Instant>,
    settled_at: Option<Instant>,
}

impl Stages {
    pub fn new(now: Instant) -> Self {
        Self {
            stage: Stage::Active,
            is_on_desktop: false,
            active_at: now,
            pressed_at: None,
            told_at: None,
            settled_at: None,
        }
    }

    /// Somebody is there: the wait begins again.
    pub fn touch(&mut self, now: Instant) {
        self.active_at = now;
    }

    pub fn wake(&mut self, now: Instant) {
        self.touch(now);
        self.stage = Stage::Active;
    }

    pub fn tick(&mut self, now: Instant, settings: &Settings, screen: Screen) -> Tick {
        if self.is_on_desktop || screen == Screen::Resting {
            self.touch(now);
            return Tick::default();
        }
        // Before the return of a game: a claim that failed at the start is repeated while one runs too.
        let settles_timers = is_due(self.settled_at, now, CLAIM_EVERY);
        if settles_timers {
            self.settled_at = Some(now);
        }
        let mut tick = Tick { settles_timers, ..Tick::default() };
        if screen == Screen::Playing {
            self.touch(now);
            self.told_at = Some(now);
            tick.tells_system = true;
        } else if !settings.enabled {
            self.touch(now);
        } else {
            tick.enters = self.next(now.saturating_duration_since(self.active_at), settings);
        }
        tick
    }

    fn next(&mut self, idle: Duration, settings: &Settings) -> Option<Stage> {
        let is_past = |minutes: u32| idle >= Duration::from_secs(u64::from(minutes) * 60);
        let next = match self.stage {
            Stage::Sleep => return None,
            _ if settings.sleep_mins > 0 && is_past(settings.sleep_mins) => Stage::Sleep,
            Stage::Active if is_past(settings.screensaver_mins) => Stage::Screensaver,
            _ => return None,
        };
        self.stage = next;
        Some(next)
    }

    /// During a rest this only notes it: what the system is told would light the screen that was just put out.
    pub fn press(&mut self, now: Instant, is_resting: bool) -> Press {
        let is_first = is_due(self.pressed_at, now, LONG_SILENCE);
        self.pressed_at = Some(now);
        self.touch(now);
        if is_resting {
            return Press::default();
        }
        let tells_system = is_due(self.told_at, now, TELL_EVERY);
        if tells_system {
            self.told_at = Some(now);
        }
        let wakes = self.stage != Stage::Active;
        Press { tells_system, wakes, lights: is_first && !wakes }
    }

    /// `None`: no press yet.
    pub fn since_press(&self, now: Instant) -> Option<Duration> {
        self.pressed_at.map(|pressed| now.saturating_duration_since(pressed))
    }
}

fn is_due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= every)
}

#[cfg(test)]
mod tests {
    use serde_json::Map;

    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn on() -> Settings {
        Settings::read(&Map::new(), true)
    }

    fn start() -> (Stages, Instant) {
        let now = Instant::now();
        (Stages::new(now), now)
    }

    #[test]
    fn a_console_nobody_touches_goes_through_its_stages() {
        let (mut stages, start) = start();
        let mut enters = |minutes| stages.tick(start + MINUTE * minutes, &on(), Screen::Interface).enters;
        assert_eq!(enters(9), None);
        assert_eq!(enters(10), Some(Stage::Screensaver));
        assert_eq!(enters(11), None);
        assert_eq!(enters(20), Some(Stage::Sleep));
        assert_eq!(enters(50), None);
    }

    // spec 08 R6
    #[test]
    fn never_lets_the_screensaver_come_and_nothing_after_it() {
        let (mut stages, start) = start();
        let never = Settings { sleep_mins: 0, ..on() };
        assert_eq!(stages.tick(start, &never, Screen::Interface).enters, None);
        let late = start + MINUTE * 600;
        assert_eq!(stages.tick(late, &never, Screen::Interface).enters, Some(Stage::Screensaver));
        assert_eq!(stages.tick(late + MINUTE, &never, Screen::Interface).enters, None);
    }

    // spec 08 R4
    #[test]
    fn standby_switched_on_after_hours_waits_from_there() {
        let (mut stages, start) = start();
        let off = Settings { enabled: false, ..on() };
        let late = start + MINUTE * 300;
        assert_eq!(stages.tick(late, &off, Screen::Interface).enters, None);
        assert_eq!(stages.tick(late + MINUTE, &on(), Screen::Interface).enters, None);
    }

    // spec 08 R8, R14
    #[test]
    fn a_game_on_the_screen_holds_standby_off_and_the_system_hears_of_it_each_time() {
        for settings in [on(), Settings { enabled: false, ..on() }] {
            let (mut stages, start) = start();
            for minutes in 1..60 {
                let tick = stages.tick(start + MINUTE * minutes, &settings, Screen::Playing);
                assert!(tick.tells_system && tick.enters.is_none());
            }
            assert!(!stages.tick(start + MINUTE * 61, &settings, Screen::Interface).tells_system);
        }
    }

    // spec 08 R24
    #[test]
    fn the_timers_are_settled_once_a_minute_and_during_a_game_too() {
        let (mut stages, start) = start();
        let mut settles = |seconds| {
            stages.tick(start + Duration::from_secs(seconds), &on(), Screen::Playing).settles_timers
        };
        assert_eq!([0, 15, 30, 45, 60, 75].map(&mut settles), [true, false, false, false, true, false]);
    }

    // spec 08 R18, R39
    #[test]
    fn on_the_desktop_and_during_a_rest_the_watcher_only_restarts_the_clock() {
        let (mut stages, start) = start();
        assert_eq!(stages.tick(start + MINUTE * 90, &on(), Screen::Resting), Tick::default());
        stages.is_on_desktop = true;
        assert_eq!(stages.tick(start + MINUTE * 180, &on(), Screen::Interface), Tick::default());
        stages.is_on_desktop = false;
        assert_eq!(stages.tick(start + MINUTE * 185, &on(), Screen::Interface).enters, None);
    }

    // spec 08 R12
    #[test]
    fn a_burst_of_presses_is_told_once_in_two_seconds() {
        let (mut stages, start) = start();
        let mut tells = |millis| stages.press(start + Duration::from_millis(millis), false).tells_system;
        assert_eq!([0, 300, 1900, 2000, 2100].map(&mut tells), [true, false, false, true, false]);
    }

    // spec 08 R13
    #[test]
    fn only_the_first_press_after_a_silence_lights_the_screen() {
        let (mut stages, start) = start();
        let mut lights = |seconds| stages.press(start + Duration::from_secs(seconds), false).lights;
        assert_eq!([0, 1, 50, 109, 169, 170].map(&mut lights), [true, false, false, false, true, false]);
    }

    #[test]
    fn a_press_ends_a_stage() {
        let (mut stages, start) = start();
        stages.stage = Stage::Screensaver;
        assert_eq!(stages.press(start, false), Press { tells_system: true, wakes: true, lights: false });
    }

    // spec 08 R39
    #[test]
    fn a_press_during_a_rest_tells_the_system_nothing() {
        let (mut stages, start) = start();
        assert_eq!(stages.press(start, true), Press::default());
        assert_eq!(stages.since_press(start + MINUTE), Some(MINUTE));
    }
}
