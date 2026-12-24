//! Spec 04 §2.

use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{delete, get, patch, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{PlayRow, Profile, Scope, people, placement, playtime, profile::even_null, settings_panel};
use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, text},
    launch,
    server::{JsonBody, Path, Query},
};

/// Small files and a database, on a disk that may have to wake.
const LIMIT: Duration = Duration::from_secs(10);
/// Of what names a thing. A name a player types may be longer: he is told what fits.
const LONGEST_ID: usize = 64;
const LONGEST_NAME: usize = 200;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/profiles", get(list).post(create))
        .route("/api/profiles/active", get(active).put(switch))
        .route("/api/profiles/auto-login", put(set_auto_login))
        .route("/api/profiles/{profile_id}", patch(update).delete(remove))
        .route("/api/profiles/{profile_id}/controllers", post(add_pad))
        .route("/api/profiles/{profile_id}/controllers/{controller_id}", delete(remove_pad))
        .route("/api/playtime", get(all_hours))
        .route("/api/playtime/system/{system_id}", get(hours_of_system))
        .route("/api/playtime/game/{*game_key}", get(hours_of_game))
        .route("/api/pergame/{system_id}", get(settings_of_game))
        .route("/api/pergame/{system_id}/open", post(open_window))
        .route("/api/pergame/{system_id}/profile", post(act_on_preset))
}

async fn work<T: Send + 'static>(
    app: &App,
    family: &'static str,
    work: impl FnOnce(&App) -> Result<T> + Send + 'static,
) -> Result<T> {
    let of_worker = app.clone();
    app.workers.run(family, LIMIT, move || work(&of_worker)).await
}

fn refuse_longer(name: &str, text: Option<&str>, longest: usize) -> Result<()> {
    if text.is_some_and(|text| text.chars().count() > longest) {
        return Err(Error::invalid(format!("`{name}` has more than {longest} characters.")));
    }
    Ok(())
}

async fn list(State(app): State<App>) -> Result<Json<Value>> {
    work(&app, "profiles", people::list).await.map(Json)
}

async fn active(State(app): State<App>) -> Result<Json<Profile>> {
    work(&app, "profiles", people::active).await.map(Json)
}

#[derive(Deserialize)]
struct NewProfile {
    name: String,
    color: Option<String>,
    avatar: Option<String>,
}

async fn create(State(app): State<App>, JsonBody(new): JsonBody<NewProfile>) -> Result<Json<Profile>> {
    refuse_longer("name", Some(&new.name), LONGEST_NAME)?;
    let create = move |app: &App| people::create(app, &new.name, new.color, new.avatar);
    work(&app, "profiles", create).await.map(Json)
}

#[derive(Deserialize)]
struct AutoLogin {
    enabled: bool,
}

async fn set_auto_login(State(app): State<App>, JsonBody(asked): JsonBody<AutoLogin>) -> Result<Json<Value>> {
    work(&app, "profiles", move |app| people::set_auto_login(app, asked.enabled)).await?;
    Ok(Json(json!({"auto_login": asked.enabled})))
}

#[derive(Deserialize)]
struct Named {
    id: String,
}

async fn switch(State(app): State<App>, JsonBody(asked): JsonBody<Named>) -> Result<Json<Profile>> {
    refuse_longer("id", Some(&asked.id), LONGEST_ID)?;
    // Under the lock of the saves: a launch that comes now places those of whoever plays after this.
    let held = placement::lock(&app).await?;
    let switch = move |app: &App| {
        let _held = held;
        // Its saves may be placed already, and `session` does not show it yet.
        launch::check_free(app)?;
        people::switch(app, &asked.id, launch::session(app))
    };
    work(&app, "profiles", switch).await.map(Json)
}

/// An absent key changes nothing. `null` is no picture, or the built-in look.
#[derive(Deserialize)]
struct Changes {
    name: Option<String>,
    color: Option<String>,
    #[serde(default, deserialize_with = "even_null")]
    avatar: Option<Option<String>>,
    #[serde(default, deserialize_with = "even_null")]
    theme: Option<Option<String>>,
}

async fn update(
    State(app): State<App>,
    Path(id): Path<String>,
    JsonBody(asked): JsonBody<Changes>,
) -> Result<Json<Profile>> {
    let Changes { name, color, avatar, theme } = asked;
    refuse_longer("name", name.as_deref(), LONGEST_NAME)?;
    refuse_longer("theme", theme.as_ref().and_then(Option::as_deref), LONGEST_ID)?;
    let edit = people::Edit { name, color, avatar, theme };
    work(&app, "profiles", move |app| people::update(app, &id, edit)).await.map(Json)
}

async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let held = placement::lock(&app).await?;
    let delete = move |app: &App| {
        let _held = held;
        launch::check_free(app)?;
        people::delete(app, &id, launch::session(app))
    };
    Ok(Json(json!({"active": work(&app, "profiles", delete).await?})))
}

async fn add_pad(
    State(app): State<App>,
    Path(id): Path<String>,
    JsonBody(pad): JsonBody<Named>,
) -> Result<Json<Profile>> {
    refuse_longer("id", Some(&pad.id), LONGEST_ID)?;
    work(&app, "profiles", move |app| people::add_pad(app, &id, &pad.id)).await.map(Json)
}

async fn remove_pad(
    State(app): State<App>,
    Path((id, pad)): Path<(String, String)>,
) -> Result<Json<Profile>> {
    work(&app, "profiles", move |app| people::remove_pad(app, &id, &pad)).await.map(Json)
}

async fn hours(app: &App) -> Result<Vec<PlayRow>> {
    work(app, "playtime", |app| playtime::playtime(app, Scope::ActiveProfile)).await
}

async fn all_hours(State(app): State<App>) -> Result<Json<Vec<PlayRow>>> {
    hours(&app).await.map(Json)
}

async fn hours_of_system(State(app): State<App>, Path(system): Path<String>) -> Result<Json<Vec<PlayRow>>> {
    let mut rows = hours(&app).await?;
    rows.retain(|row| row.game.system_id.as_str() == system);
    rows.sort_by_key(|row| std::cmp::Reverse(row.total_secs));
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct OfSystem {
    system_id: Option<String>,
}

/// Without a system: the sum over all of them, and no `system_id`.
async fn hours_of_game(
    State(app): State<App>,
    Path(key): Path<String>,
    Query(OfSystem { system_id }): Query<OfSystem>,
) -> Result<Json<Value>> {
    let is_asked = |row: &PlayRow| {
        row.game.game_key == key && system_id.as_ref().is_none_or(|id| row.game.system_id.as_str() == id)
    };
    let rows: Vec<_> = hours(&app).await?.into_iter().filter(is_asked).collect();
    let mut answer = json!({
        "game_key": key,
        "total_secs": rows.iter().map(|row| row.total_secs).sum::<u64>(),
        "session_count": rows.iter().map(|row| row.session_count).sum::<u64>(),
        "last_played": rows.iter().filter_map(|row| row.last_played.as_ref()).max(),
    });
    if let (Some(system), Some(answer)) = (system_id, answer.as_object_mut()) {
        answer.insert("system_id".to_owned(), system.into());
    }
    Ok(Json(answer))
}

fn system(written: &str) -> Result<SystemId> {
    SystemId::parse(written).ok_or_else(|| Error::bad_request("Invalid system id"))
}

#[derive(Deserialize)]
struct OfGame {
    #[serde(default)]
    rom: String,
}

async fn settings_of_game(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(OfGame { rom }): Query<OfGame>,
) -> Result<Json<Value>> {
    let system = system(&id)?;
    work(&app, "pergame", move |app| settings_panel::state(app, &system, &rom)).await.map(Json)
}

#[derive(Deserialize)]
struct PresetAction {
    rom: String,
    action: String,
}

async fn act_on_preset(
    State(app): State<App>,
    Path(id): Path<String>,
    JsonBody(PresetAction { rom, action }): JsonBody<PresetAction>,
) -> Result<Json<Value>> {
    let system = system(&id)?;
    let act = move |app: &App| settings_panel::act_on_preset(app, &system, &rom, &action);
    work(&app, "pergame", act).await.map(Json)
}

async fn open_window(
    State(app): State<App>,
    Path(id): Path<String>,
    JsonBody(OfGame { rom }): JsonBody<OfGame>,
) -> Result<Json<Value>> {
    let system = system(&id)?;
    let plan = work(&app, "pergame", move |app| settings_panel::window(app, &system)).await?;
    launch::start(&app, plan).await?;
    let opened = Some(text::base_name(&rom)).filter(|name| !name.is_empty());
    Ok(Json(json!({"ok": true, "opened": opened})))
}
