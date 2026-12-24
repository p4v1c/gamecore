//! The idle timers of the desktop. They see neither a pad nor a game: a console stops them, notes what they
//! were, and gives them back when it goes. Spec 08 §1.3.

use platform::{IdleTimers, Screen, crash_point};
use serde_json::{Map, Value};

use super::note::Note;
use crate::foundation::errors::{Error, Result};

/// Stops them. Those that already are belong to their owner, or were noted by an earlier claim.
pub fn claim(screen: &dyn Screen, note: &Note) -> Result<()> {
    let Some(current) = screen.idle_timers()? else { return Ok(()) };
    let never = screen.never_idle();
    if current == never {
        return Ok(());
    }
    let is_first = read(screen, note)?.is_empty();
    if is_first {
        note.write(current.0.as_object().ok_or_else(|| Error::unavailable("timers without a name"))?)?;
        crash_point("idle timers:noted");
    }
    let taken = screen.set_idle_timers(&never);
    if taken.is_err() && is_first && screen.idle_timers().is_ok_and(|now| now.as_ref() == Some(&current)) {
        // Nothing changed: the note would later write an old value over a new one of the owner.
        note.forget()?;
    }
    taken?;
    log::info!("the idle timers of the PC are stopped, they were {}", current.0);
    Ok(())
}

/// Gives them back. A refusal keeps the note for the next time.
pub fn release(screen: &dyn Screen, note: &Note) -> Result<()> {
    let before = read(screen, note)?;
    if !before.is_empty() {
        let before = IdleTimers(Value::Object(before));
        screen.set_idle_timers(&before)?;
        crash_point("idle timers:given back");
        log::info!("the idle timers of the PC are given back: {}", before.0);
    }
    note.forget()
}

fn read(screen: &dyn Screen, note: &Note) -> Result<Map<String, Value>> {
    let never = screen.never_idle();
    let names: Vec<&str> = never.0.as_object().into_iter().flat_map(Map::keys).map(String::as_str).collect();
    note.read(&names)
}
