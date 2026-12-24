//! What a test, or `/api/dev/<event>`, does to the fake PC.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde_json::Value;

use crate::{Error, Os, Result};

type Handler = Box<dyn Fn(&Value) -> Result<()> + Send + Sync>;

pub struct Controls {
    pub system: Os,
    pub sandbox: PathBuf,
    calls: Mutex<Vec<String>>,
    refused: Mutex<HashSet<String>>,
    events: Mutex<HashMap<&'static str, Handler>>,
}

impl Controls {
    pub(super) fn new(sandbox: &Path, system: Os) -> Self {
        Self {
            system,
            sandbox: sandbox.to_owned(),
            calls: Mutex::default(),
            refused: Mutex::default(),
            events: Mutex::default(),
        }
    }

    /// Notes one action asked of the PC, and answers whether the test lets it succeed.
    pub(super) fn act(&self, concern: &str, what: impl AsRef<str>) -> Result<()> {
        lock(&self.calls).push(format!("{concern}: {}", what.as_ref()));
        self.check(concern)
    }

    /// The same for a question, which is not noted.
    pub(super) fn check(&self, concern: &str) -> Result<()> {
        if lock(&self.refused).contains(concern) {
            return Err(Error::other(format!("the fake PC refuses {concern}")));
        }
        Ok(())
    }

    /// Everything the PC was asked to do, in order: `audio: volume 30`.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    /// From now on every call of this concern fails, or works again.
    pub fn refuse(&self, concern: &str, is_refused: bool) {
        let mut refused = lock(&self.refused);
        if is_refused {
            refused.insert(concern.to_owned());
        } else {
            refused.remove(concern);
        }
    }

    /// Declares an event. Each file does it for its own concern.
    pub(super) fn on(
        &self,
        event: &'static str,
        handler: impl Fn(&Value) -> Result<()> + Send + Sync + 'static,
    ) {
        lock(&self.events).insert(event, Box::new(handler));
    }

    /// Makes something happen. `Unavailable`: no such event.
    pub fn happen(&self, event: &str, body: &Value) -> Result<()> {
        lock(&self.events).get(event).ok_or(Error::Unavailable)?(body)
    }

    pub fn events(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = lock(&self.events).keys().copied().collect();
        names.sort_unstable();
        names
    }
}

/// A lock a failed test cannot poison for the next one.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
