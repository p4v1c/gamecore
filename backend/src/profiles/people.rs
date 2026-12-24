//! Who plays here: listing, making, changing and switching profiles. Spec 04 §1.1, §2.1. Everything blocks.

use std::{fs, sync::Arc};

use serde_json::{Value, json};

use super::{
    Profile, ProfilePad, declared_saves,
    profile::{Book, PALETTE, check_look},
};
use crate::{
    App, controllers,
    foundation::{Error, Event, errors::Result, log_files::mask_mac, paths},
    launch::{SessionKind, SessionView},
    themes,
};

/// What a `PATCH` changes: `None` was not sent.
#[derive(Debug, Default)]
pub struct Edit {
    pub name: Option<String>,
    pub color: Option<String>,
    pub avatar: Option<Option<String>>,
    pub theme: Option<Option<String>>,
}

/// The file, made with one profile the first time: the id must be the same at the next call.
fn book(app: &App) -> Result<Arc<Book>> {
    use crate::foundation::json_store::Loaded;
    match app.profiles.people.load() {
        Loaded::Good(book) => Ok(book),
        // A broken file is put aside by this write. One that cannot be read refuses it, and stays.
        Loaded::Missing | Loaded::Unreadable(_) => {
            change(app, |_| Ok(()))?;
            Ok(app.profiles.people.read())
        }
    }
}

fn change<R>(app: &App, change: impl FnOnce(&mut Book) -> Result<R>) -> Result<R> {
    let folder = app.paths.profiles();
    if !folder.exists() {
        // Not its parents: they are missing only when the disk is unplugged.
        fs::create_dir(&folder)?;
    }
    app.profiles.people.change(|book| {
        if book.profiles.is_empty() {
            book.profiles.push(Profile::first()?);
            book.repair();
        }
        change(book)
    })
}

pub fn active(app: &App) -> Result<Profile> {
    let book = book(app)?;
    book.find(&book.active).cloned()
}

/// The body of `GET /profiles`.
pub fn list(app: &App) -> Result<Value> {
    let mut answer = serde_json::to_value(&*book(app)?)?;
    let palette = PALETTE.map(|(color, name)| json!({"color": color, "name": name}));
    let (separate, shared) = declared_saves::labels(app);
    if let Some(answer) = answer.as_object_mut() {
        answer.insert("palette".to_owned(), palette.to_vec().into());
        answer.insert("separate_saves".to_owned(), separate.into());
        answer.insert("shared_saves".to_owned(), shared.into());
    }
    Ok(answer)
}

pub fn set_auto_login(app: &App, is_on: bool) -> Result<()> {
    change(app, |book| {
        book.auto_login = is_on;
        Ok(())
    })
}

pub fn create(app: &App, name: &str, color: Option<String>, avatar: Option<String>) -> Result<Profile> {
    // Its own from the start: it never inherits what somebody else picked.
    let theme = themes::shipped(app);
    let made = change(app, |book| {
        if book.primary()?.name.is_empty() {
            return Err(Error::conflict("Name the first profile before adding another."));
        }
        let name = book.clean_name(name, None)?;
        check_look(color.as_deref(), avatar.as_deref())?;
        let color = color.unwrap_or_else(|| book.free_color().to_owned());
        let made = Profile { theme: Some(theme), ..Profile::new(name, color, avatar)? };
        book.profiles.push(made.clone());
        Ok(made)
    })?;
    announce(app, false);
    Ok(made)
}

pub fn update(app: &App, id: &str, edit: Edit) -> Result<Profile> {
    let is_theme_usable = edit.theme.as_ref().is_none_or(|theme| is_usable(app, theme.as_deref()));
    let is_theme_sent = edit.theme.is_some();
    let (changed, is_active) = change(app, |book| {
        book.find(id)?;
        let name = edit.name.map(|name| book.clean_name(&name, Some(id))).transpose()?;
        check_look(edit.color.as_deref(), edit.avatar.as_ref().and_then(Option::as_deref))?;
        if !is_theme_usable {
            return Err(Error::bad_request("That theme cannot be used."));
        }
        let is_active = book.active == id;
        let profile = book.find_mut(id)?;
        if let Some(name) = name {
            profile.name = name;
        }
        if let Some(color) = edit.color {
            profile.color = color;
        }
        if let Some(avatar) = edit.avatar {
            profile.avatar = avatar;
        }
        if edit.theme.is_some() {
            profile.theme = edit.theme;
        }
        Ok((profile.clone(), is_active))
    })?;
    if is_theme_sent && is_active {
        wear_theme(app, &changed);
    }
    announce(app, false);
    Ok(changed)
}

// ponytail: only looks for the theme's files; `themes` knows whether it loads, and refuses it then.
fn is_usable(app: &App, theme: Option<&str>) -> bool {
    theme.is_none_or(|id| {
        !id.contains(['/', '\\'])
            && paths::existing_inside(&app.paths.themes(), &format!("{id}/theme.json")).is_some()
    })
}

/// Removes the record only: the saves and the hours of that person stay on the disk.
pub fn delete(app: &App, id: &str, session: SessionView) -> Result<String> {
    let game = game_in_progress(session);
    let (active, is_switched) = change(app, |book| {
        let profile = book.find(id)?;
        if book.profiles.len() == 1 {
            return Err(Error::conflict("The last profile cannot be deleted."));
        }
        // Another primary would find the saves made before profiles, and lose his own.
        if profile.primary {
            return Err(Error::conflict(format!(
                "{} keeps the saves made before profiles and cannot be deleted.",
                profile.name
            )));
        }
        let was_active = book.active == id;
        if was_active {
            refuse_mid_game(game.as_deref())?;
            book.active = book.primary()?.id.to_string();
        }
        book.profiles.retain(|profile| profile.id.as_str() != id);
        Ok((book.active.clone(), was_active))
    })?;
    if is_switched {
        wear_theme(app, &self::active(app)?);
    }
    announce(app, is_switched);
    Ok(active)
}

pub fn switch(app: &App, id: &str, session: SessionView) -> Result<Profile> {
    let game = game_in_progress(session);
    let (worn, shipped) = (themes::active(app), themes::shipped(app));
    let (arrived, is_switched) = change(app, |book| {
        book.find(id)?;
        if book.active == id {
            return Ok((book.find(id)?.clone(), false));
        }
        refuse_mid_game(game.as_deref())?;
        Ok((book.switch(id, worn, shipped)?, true))
    })?;
    if is_switched {
        wear_theme(app, &arrived);
    }
    announce(app, is_switched);
    Ok(arrived)
}

/// What is on the screen or suspended, but no application: those keep no save that follows a person.
fn game_in_progress(session: SessionView) -> Option<String> {
    let mut games = session.front.into_iter().chain(session.background);
    games.find(|row| row.kind == SessionKind::Game).map(|row| row.game.game_key)
}

/// The emulator was pointed at the saves of who started it, and a suspended game goes on without a new start.
fn refuse_mid_game(game: Option<&str>) -> Result<()> {
    game.map_or(Ok(()), |game| Err(Error::conflict(format!("Close {game} before switching profile."))))
}

/// Puts on what this profile wore last. A theme that is gone or broken leaves the screen as it is.
fn wear_theme(app: &App, profile: &Profile) {
    let Some(theme) = &profile.theme else { return };
    if *theme == themes::active(app) {
        return;
    }
    if let Err(error) = themes::choose(app, theme.as_deref()) {
        log::warn!("the theme {theme:?} of profile {} is not put on: {}", profile.id, error.words());
    }
}

/// The theme just chosen is the active profile's from now on. Nothing on a box without profiles.
pub fn remember_theme(app: &App, theme: Option<&str>) -> Result<()> {
    if book(app)?.primary()?.name.is_empty() {
        return Ok(());
    }
    change(app, |book| {
        let active = book.active.clone();
        book.find_mut(&active)?.theme = Some(theme.map(str::to_owned));
        Ok(())
    })
}

/// Shows a connected pad on this profile, and on no other.
pub fn add_pad(app: &App, id: &str, pad: &str) -> Result<Profile> {
    // Its name comes from the pad, never from who asks.
    let pad = controllers::pads(app)
        .into_iter()
        .find(|connected| connected.key == pad)
        .ok_or_else(|| Error::not_found("That controller is not connected. Turn it on, then try again."))?;
    show_pad(app, id, &ProfilePad { id: pad.key, name: pad.label })
}

fn show_pad(app: &App, id: &str, pad: &ProfilePad) -> Result<Profile> {
    let profile = change(app, |book| {
        book.find(id)?;
        for pads in book.profiles.iter_mut().filter_map(|profile| profile.controllers.as_mut()) {
            pads.retain(|shown| shown.id != pad.id);
        }
        let profile = book.find_mut(id)?;
        profile.controllers.get_or_insert_default().push(pad.clone());
        Ok(profile.clone())
    })?;
    log::info!("the pad {} is shown on profile {id}", shown_key(&pad.id));
    announce(app, false);
    Ok(profile)
}

pub fn remove_pad(app: &App, id: &str, pad: &str) -> Result<Profile> {
    let profile = change(app, |book| {
        let profile = book.find_mut(id)?;
        let pads = profile.controllers.get_or_insert_default();
        let shown = pads.len();
        pads.retain(|shown| shown.id != pad);
        if pads.len() == shown {
            return Err(Error::not_found("That controller is not on this profile."));
        }
        Ok(profile.clone())
    })?;
    log::info!("the pad {} is not shown on profile {id} any more", shown_key(pad));
    announce(app, false);
    Ok(profile)
}

/// An address is private; `054c:0ce6` names a model.
fn shown_key(key: &str) -> String {
    if key.matches(':').count() == 5 { mask_mac(key) } else { key.to_owned() }
}

/// Labels follow names and pads: every write may change them. `is_switched`: hours and recents too.
fn announce(app: &App, is_switched: bool) {
    match active(app).and_then(|active| Ok(serde_json::to_value(active)?)) {
        Ok(active) => app.events.send(&Event::ProfilesChanged { active }),
        Err(error) => log::error!("the change of a profile is not announced: {}", error.words()),
    }
    if is_switched {
        app.events.send(&Event::PlaytimeRekeyed { moved: 0 });
    }
}

#[cfg(test)]
mod tests;
