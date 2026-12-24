//! What a test, or `/api/dev/<event>`, does to the fake PC.

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde_json::{Value, json};

use crate::{Error, Os, Result};

type Handler = Box<dyn Fn(&Value) -> Result<()> + Send + Sync>;

/// The event every concern has: it fails from now on, or works again with `"refuses": false`.
const REFUSE: &str = "refuse";

pub struct Controls {
    pub system: Os,
    pub sandbox: PathBuf,
    calls: Mutex<Vec<String>>,
    refused: Mutex<HashSet<String>>,
    /// With the body each one takes, as an example.
    events: Mutex<BTreeMap<&'static str, (Value, Handler)>>,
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

    /// Declares an event. Each file does it for its own concern. `example`: the body it takes, `null` for none.
    pub(super) fn on(
        &self,
        event: &'static str,
        example: Value,
        handler: impl Fn(&Value) -> Result<()> + Send + Sync + 'static,
    ) {
        lock(&self.events).insert(event, (example, Box::new(handler)));
    }

    /// Makes something happen. `Unavailable`: no such event.
    pub fn happen(&self, event: &str, body: &Value) -> Result<()> {
        if event == REFUSE {
            let concern = body["concern"].as_str().ok_or_else(|| Error::other("concern: which one?"))?;
            self.refuse(concern, body["refuses"] != false);
            return Ok(());
        }
        let events = lock(&self.events);
        let (_, handler) = events.get(event).ok_or(Error::Unavailable)?;
        handler(body)
    }

    /// What can happen, with an example of its body.
    pub fn events(&self) -> BTreeMap<&'static str, Value> {
        let mut events: BTreeMap<_, _> =
            lock(&self.events).iter().map(|(name, (example, _))| (*name, example.clone())).collect();
        events.insert(REFUSE, json!({"concern": "audio", "refuses": true}));
        events
    }
}

/// A lock a failed test cannot poison for the next one.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
