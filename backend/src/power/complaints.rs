//! What the PC refuses, said once and not at every tick.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use crate::foundation::errors::Result;

#[derive(Default)]
pub struct Complaints(Mutex<HashMap<&'static str, String>>);

impl Complaints {
    /// Logs a refusal when it is another than the last one of the same `subject`. Gives whether it worked.
    pub fn hear<T>(&self, subject: &'static str, answer: &Result<T>) -> bool {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Err(error) = answer else {
            known.remove(subject);
            return true;
        };
        let words = error.words();
        if known.get(subject) != Some(&words) {
            log::warn!("{subject}: {words}");
            known.insert(subject, words);
        }
        false
    }
}
