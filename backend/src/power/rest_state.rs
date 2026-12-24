//! Where the PC is between two sleeps, and what each word of the system then means. Nothing here asks the PC
//! for anything. Spec 08 §1.4, §1.5.

use std::time::{Duration, Instant};

use platform::SleepModel;

/// Reading the end of the press that chose the rest as "wake up" would end it at once.
const PRESS_GUARD: Duration = Duration::from_secs(3);
/// A Modern Standby screen that comes back so soon was woken by what was still moving.
const EARLY_WAKE: Duration = Duration::from_secs(5);
const MOST_RESLEEPS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    GoingToSleep,
    Woke,
    ScreenOff,
    ScreenOn,
    /// A pad was pressed. In Modern Standby the server runs: that alone says the PC is awake.
    Press,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    Nothing,
    Sleep,
    Wake,
    SleepAgain,
}

/// A rest by Modern Standby whose screen went off.
#[derive(Debug, Clone, Copy)]
struct Dark {
    since: Instant,
    resleeps: u32,
}

#[derive(Debug, Default)]
pub struct RestState {
    /// Somebody chose to rest: launches are refused until the wake.
    pub is_resting: bool,
    /// From the announcement of a sleep to a TV that shows a picture again.
    pub is_sleeping: bool,
    /// The games were closed for this sleep, perhaps not to the end.
    pub was_swept: bool,
    pub resumes: u64,
    /// Counts the rests, so that what one leaves behind does not touch the next.
    pub rest_number: u64,
    slept_at: Option<Instant>,
    dark: Option<Dark>,
}

impl RestState {
    pub fn is_busy(&self) -> bool {
        self.is_resting || self.is_sleeping
    }

    /// `None`: one is on its way already.
    pub fn begin(&mut self) -> Option<u64> {
        if self.is_resting {
            return None;
        }
        self.is_resting = true;
        self.rest_number += 1;
        Some(self.rest_number)
    }

    pub fn announce(&mut self, now: Instant) {
        self.is_sleeping = true;
        self.slept_at = Some(now);
    }

    /// The screen goes off for a Modern Standby rest.
    pub fn darken(&mut self, now: Instant) {
        let resleeps = self.dark.map_or(0, |dark| dark.resleeps + 1);
        self.dark = Some(Dark { since: now, resleeps });
    }

    /// It is off now: what still moves is counted from here.
    pub fn darkened(&mut self, now: Instant) {
        if let Some(dark) = &mut self.dark {
            dark.since = now;
        }
    }

    /// The system refused: nothing to wake from.
    pub fn call_off(&mut self) {
        self.is_sleeping = false;
        self.end_rest();
    }

    /// Launches are allowed again. `is_sleeping` stays until the TV shows a picture.
    pub fn end_rest(&mut self) {
        self.is_resting = false;
        self.dark = None;
    }

    pub fn show(&mut self) -> u64 {
        self.is_sleeping = false;
        self.resumes += 1;
        self.resumes
    }

    /// A sleep counts once, and a wake only after a sleep: some PCs say both by two ways.
    pub fn meaning(&self, word: Word, model: SleepModel, now: Instant) -> Meaning {
        let is_modern = model == SleepModel::ModernStandby;
        match word {
            Word::GoingToSleep if !self.is_sleeping => Meaning::Sleep,
            Word::Woke if self.is_sleeping => Meaning::Wake,
            Word::ScreenOff if is_modern && self.is_resting && !self.is_sleeping => Meaning::Sleep,
            Word::ScreenOn if is_modern && self.is_sleeping => {
                let may_again = self.dark.is_some_and(|dark| dark.resleeps < MOST_RESLEEPS);
                if may_again && self.is_settling(now) { Meaning::SleepAgain } else { Meaning::Wake }
            }
            Word::Press if self.is_sleeping && self.dark.is_some() && self.is_guard_over(now) => {
                Meaning::Wake
            }
            _ => Meaning::Nothing,
        }
    }

    /// Whether a press is a new one, and not the end of the one that chose the rest.
    pub fn is_guard_over(&self, now: Instant) -> bool {
        let is_old = |since: Instant| now.saturating_duration_since(since) >= PRESS_GUARD;
        self.slept_at.is_some_and(is_old) && !self.is_settling(now)
    }

    fn is_settling(&self, now: Instant) -> bool {
        self.dark.is_some_and(|dark| now.saturating_duration_since(dark.since) < EARLY_WAKE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    // spec 08 R50, R44
    #[test]
    fn what_each_word_means() {
        use Meaning::{Nothing, Sleep, Wake};
        use SleepModel::{ModernStandby, Suspend};
        let now = Instant::now();
        for (word, model, is_resting, is_sleeping, wanted) in [
            (Word::GoingToSleep, Suspend, false, false, Sleep),
            (Word::GoingToSleep, Suspend, true, true, Nothing),
            (Word::GoingToSleep, ModernStandby, false, false, Sleep),
            (Word::Woke, Suspend, false, true, Wake),
            (Word::Woke, Suspend, true, false, Nothing),
            (Word::ScreenOff, Suspend, true, false, Nothing),
            (Word::ScreenOff, ModernStandby, false, false, Nothing),
            (Word::ScreenOff, ModernStandby, true, false, Sleep),
            (Word::ScreenOff, ModernStandby, true, true, Nothing),
            (Word::ScreenOn, Suspend, true, true, Nothing),
            (Word::ScreenOn, ModernStandby, false, false, Nothing),
            (Word::ScreenOn, ModernStandby, true, true, Wake),
        ] {
            let state = RestState { is_resting, is_sleeping, ..RestState::default() };
            let case = format!("{word:?} {model:?} resting {is_resting} sleeping {is_sleeping}");
            assert_eq!(state.meaning(word, model, now), wanted, "{case}");
        }
    }

    fn dark_since(start: Instant) -> RestState {
        let mut state = RestState::default();
        state.begin().unwrap();
        state.announce(start);
        state.darken(start);
        state
    }

    // spec 08 R37
    #[test]
    fn a_screen_back_at_once_is_put_out_three_times() {
        let mut now = Instant::now();
        let mut state = dark_since(now);
        for _ in 0..MOST_RESLEEPS {
            now += SECOND;
            let meaning = state.meaning(Word::ScreenOn, SleepModel::ModernStandby, now);
            assert_eq!(meaning, Meaning::SleepAgain);
            state.darken(now);
        }
        assert_eq!(state.meaning(Word::ScreenOn, SleepModel::ModernStandby, now + SECOND), Meaning::Wake);
        let state = dark_since(now);
        assert_eq!(state.meaning(Word::ScreenOn, SleepModel::ModernStandby, now + EARLY_WAKE), Meaning::Wake);
    }

    // spec 08 R36, R37
    #[test]
    fn the_press_that_chose_the_rest_is_not_the_wake_and_a_later_one_is() {
        let start = Instant::now();
        let mut state = RestState::default();
        state.begin().unwrap();
        state.announce(start);
        assert!(!state.is_guard_over(start + SECOND));
        assert!(state.is_guard_over(start + PRESS_GUARD));
        let press = |state: &RestState, now| state.meaning(Word::Press, SleepModel::ModernStandby, now);
        assert_eq!(press(&state, start + PRESS_GUARD), Meaning::Nothing, "the screen is not off yet");
        state.darken(start + PRESS_GUARD);
        assert_eq!(press(&state, start + EARLY_WAKE), Meaning::Nothing, "what moved is still settling");
        assert_eq!(press(&state, start + PRESS_GUARD + EARLY_WAKE), Meaning::Wake);
    }

    // spec 08 R31, R48
    #[test]
    fn a_rest_begins_once_and_a_wake_counts_when_the_tv_shows_a_picture() {
        let mut state = RestState::default();
        assert_eq!((state.begin(), state.begin()), (Some(1), None));
        state.announce(Instant::now());
        state.end_rest();
        assert!(state.is_sleeping && !state.is_resting);
        assert_eq!(state.resumes, 0);
        assert_eq!(state.show(), 1);
        assert!(!state.is_busy());
        assert_eq!(state.begin(), Some(2));
        state.call_off();
        assert!(!state.is_busy());
        assert_eq!(state.resumes, 1);
    }
}
