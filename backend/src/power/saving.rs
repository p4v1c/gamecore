//! Saves power while the screen is dark, on a console only. Spec 08 §1.2.

use platform::{PowerPlan, Screen};
use serde_json::Map;

use super::note::Note;
use crate::foundation::errors::Result;

const PLAN: &str = "plan";

pub fn save(screen: &dyn Screen, note: &Note) -> Result<()> {
    let is_noted = !note.read(&[PLAN])?.is_empty();
    let current = screen.power_plan()?;
    let is_first = current.is_some() && !is_noted;
    if let (Some(plan), false) = (current, is_noted) {
        note.write(&Map::from_iter([(PLAN.to_owned(), plan.into())]))?;
    }
    let chosen = screen.choose_power_plan(&PowerPlan::Saving);
    if chosen.is_err() && is_first {
        note.forget()?;
    }
    Ok(chosen?)
}

/// A noted plan comes back in every mode: a console may have become an application since.
pub fn restore(screen: &dyn Screen, note: &Note, is_console: bool) -> Result<()> {
    if let Some(plan) = note.read(&[PLAN])?.get(PLAN).and_then(|plan| plan.as_str()) {
        screen.choose_power_plan(&PowerPlan::Named(plan.to_owned()))?;
        return note.forget();
    }
    if is_console && screen.power_plan()?.is_none() {
        screen.choose_power_plan(&PowerPlan::Full)?;
    }
    Ok(())
}
