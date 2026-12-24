//! Who guessed wrong, and how long they wait. Spec 01 §2.11.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// The fifth wrong password in a row is the first that costs something.
const FREE: u32 = 4;
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(900);
/// Wrong passwords, from anywhere, that slow down everybody who had one.
const MANY: u32 = 25;
const WAIT_AFTER_MANY: Duration = Duration::from_secs(60);
/// Then all are forgotten: a phone can invent addresses without end.
const ADDRESSES: usize = 1000;

#[derive(Default)]
pub struct Attempts {
    failed: HashMap<String, Failed>,
    of_everybody: u32,
    all_wait_until: Option<Instant>,
}

#[derive(Default)]
struct Failed {
    in_a_row: u32,
    until: Option<Instant>,
}

impl Attempts {
    /// Seconds this address has to wait. `None`: it may try.
    ///
    /// One that never failed is never held back: anybody could otherwise lock the owner out by guessing.
    pub fn wait_of(&self, address: &str, now: Instant) -> Option<u64> {
        let until = self.failed.get(address)?.until.max(self.all_wait_until)?;
        let left = until.checked_duration_since(now).filter(|left| !left.is_zero())?;
        Some(left.as_secs() + 1)
    }

    pub fn count_failure(&mut self, address: &str, now: Instant) {
        if self.failed.len() > ADDRESSES {
            self.failed.clear();
        }
        let failed = self.failed.entry(address.to_owned()).or_default();
        failed.in_a_row = failed.in_a_row.saturating_add(1);
        if let Some(doublings) = failed.in_a_row.checked_sub(FREE + 1) {
            let wait = FIRST_WAIT.saturating_mul(2_u32.saturating_pow(doublings));
            failed.until = Some(now + wait.min(LONGEST_WAIT));
        }
        self.of_everybody += 1;
        if self.of_everybody >= MANY {
            self.of_everybody = 0;
            self.all_wait_until = Some(now + WAIT_AFTER_MANY);
        }
    }

    pub fn forget(&mut self, address: &str) {
        self.failed.remove(address);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "192.0.2.77";

    fn spray(attempts: &mut Attempts, now: Instant) {
        for number in 0..30 {
            attempts.count_failure(&format!("192.0.2.{number}"), now);
        }
    }

    // spec 01 R13
    #[test]
    fn many_failures_slow_down_only_those_who_failed() {
        let (mut attempts, now) = (Attempts::default(), Instant::now());
        spray(&mut attempts, now);
        assert_eq!(attempts.wait_of(PHONE, now), None);
        assert_eq!(attempts.wait_of("192.0.2.0", now), Some(61));
        assert_eq!(attempts.wait_of("192.0.2.0", now + WAIT_AFTER_MANY), None);
    }

    // spec 01 R14
    #[test]
    fn failures_in_a_row_cost_more_and_more() {
        let (mut attempts, mut now) = (Attempts::default(), Instant::now());
        for _ in 0..4 {
            attempts.count_failure(PHONE, now);
            assert_eq!(attempts.wait_of(PHONE, now), None);
        }
        for wait in [30, 60, 120, 240, 480, 900, 900] {
            attempts.count_failure(PHONE, now);
            assert_eq!(attempts.wait_of(PHONE, now), Some(wait + 1));
            now += Duration::from_secs(wait);
            assert_eq!(attempts.wait_of(PHONE, now), None);
        }
        attempts.forget(PHONE);
        attempts.count_failure(PHONE, now);
        assert_eq!(attempts.wait_of(PHONE, now), None);
    }

    // spec 01 R14
    #[test]
    fn one_typo_does_not_tie_a_phone_to_everybody_s_failures() {
        let (mut attempts, now) = (Attempts::default(), Instant::now());
        attempts.count_failure(PHONE, now);
        spray(&mut attempts, now);
        assert_eq!(attempts.wait_of(PHONE, now), Some(61));
        attempts.forget(PHONE);
        assert_eq!(attempts.wait_of(PHONE, now), None);
    }

    #[test]
    fn invented_addresses_do_not_fill_the_memory() {
        let (mut attempts, now) = (Attempts::default(), Instant::now());
        for number in 0..5000 {
            attempts.count_failure(&number.to_string(), now);
        }
        assert!(attempts.failed.len() <= ADDRESSES + 1);
    }
}
