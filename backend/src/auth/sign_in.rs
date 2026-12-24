//! One password at a time: is it right, may this address try, and what it opens. Spec 01 §2.8, §2.11.

use std::{
    sync::{MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use super::attempts::Attempts;
use crate::{
    App,
    foundation::{errors::Result, worker::Slow},
};

/// A check takes a tenth of a second, and some seconds on a PC that swaps.
const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Nobody chose a password on this PC.
    NotSet,
    Wrong,
    /// Seconds to wait.
    TooMany(u64),
    Right {
        cookie: String,
    },
}

/// `new`: the password that replaces it when it is right.
///
/// The question "may this address try", the check and the count are one piece of work, and the workers do one
/// at a time: twenty guesses sent together would otherwise all pass the question, with 64 MB each.
pub async fn sign_in(app: &App, address: String, password: String, new: Option<String>) -> Result<Answer> {
    let of_worker = app.clone();
    let work = move || check(&of_worker, &address, &password, new.as_deref());
    app.workers.run_slow(Slow::Passwords, LIMIT, work).await
}

fn check(app: &App, address: &str, password: &str, new: Option<&str>) -> Result<Answer> {
    let credentials = &app.auth.credentials;
    if !credentials.is_set() {
        return Ok(Answer::NotSet);
    }
    if let Some(seconds) = attempts(app).wait_of(address, Instant::now()) {
        return Ok(Answer::TooMany(seconds));
    }
    if !credentials.is_right(password) {
        attempts(app).count_failure(address, Instant::now());
        return Ok(Answer::Wrong);
    }
    attempts(app).forget(address);
    if let Some(new) = new {
        credentials.set(new, false)?;
    }
    Ok(credentials.new_cookie().map_or(Answer::NotSet, |cookie| Answer::Right { cookie }))
}

fn attempts(app: &App) -> MutexGuard<'_, Attempts> {
    app.auth.attempts.lock().unwrap_or_else(PoisonError::into_inner)
}
