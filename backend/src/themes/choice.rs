//! `config/theme.json`: which theme is on. Spec 01 §3.3, §4.5.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::manifest::{self, Theme};
use crate::{
    App,
    foundation::{Error, Event, errors::Result},
};

/// What a box shows until somebody chooses.
const SHIPPED: &str = "shelf";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Choice {
    /// Outer `None`: nobody chose. Inner `None`: the built-in look was chosen, for ever. It is how a person
    /// leaves a theme that does not work.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_choice")]
    active: Option<Option<String>>,
    #[serde(flatten)]
    others: Map<String, Value>,
}

/// A key that is there with `null` is a choice, unlike an absent one.
fn read_choice<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(from).map(Some)
}

/// The theme on the screen. `None`: the built-in look. Blocks.
pub fn active(app: &App) -> Option<String> {
    match app.themes.choice.read().active.clone() {
        Some(chosen) => chosen.filter(|id| !id.is_empty()),
        None => shipped(app),
    }
}

/// What a new box, or a new profile, shows. `None` when it does not load. Blocks.
pub fn shipped(app: &App) -> Option<String> {
    let theme = manifest::read(&app.paths.themes().join(SHIPPED))?;
    theme.compatible.then_some(theme.id)
}

/// Whether this theme can be put on; the refusal says why not. The built-in look always can. Blocks.
pub fn check(app: &App, theme: Option<&str>) -> Result<()> {
    let Some(id) = theme else { return Ok(()) };
    if !manifest::is_id(id) {
        return Err(Error::bad_request("invalid theme id"));
    }
    match manifest::read(&app.paths.themes().join(id)) {
        None => Err(Error::not_found("no such theme")),
        Some(theme) if theme.compatible => Ok(()),
        Some(theme) => Err(Error::bad_request(why_not(&theme))),
    }
}

fn why_not(theme: &Theme) -> String {
    if theme.api > super::SDK_VERSION {
        format!("{} needs a newer GameCore. Update GameCore, then try again.", theme.name)
    } else {
        format!("{} cannot be used: {}.", theme.name, theme.warnings.join("; "))
    }
}

/// Puts a theme on and tells the interface. Refused, with the reason, when it cannot be used. Blocks.
pub fn choose(app: &App, theme: Option<&str>) -> Result<()> {
    check(app, theme)?;
    let chosen = theme.map(str::to_owned);
    app.themes.choice.change(|choice| {
        choice.active = Some(chosen.clone());
        Ok(())
    })?;
    app.events.send(&Event::ThemeChanged { active: chosen });
    Ok(())
}
