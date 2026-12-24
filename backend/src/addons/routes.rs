use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{command::available, installed, operation::start};
use crate::{
    App,
    foundation::{Error, Event, errors::Result, log_files::one_line},
    server::{JsonBody, Path},
};

/// One small file.
const LIMIT: Duration = Duration::from_secs(10);
/// The list may have to be fetched.
const LIST: Duration = Duration::from_secs(60);
/// The program is stopped by its own limit; this one is behind it.
const MARGIN: Duration = Duration::from_secs(5);
const LONGEST_EVENT: usize = 64;

pub fn routes() -> Router<App> {
    Router::new()
        // The one the home network reaches, for the pages of the addons.
        .route("/gc/addons", get(get_installed))
        .route("/api/addons", get(get_installed))
        .route("/api/addons/available", get(get_available))
        .route("/api/addons/notify", post(post_news))
        .route("/api/addons/{name}", delete(delete_addon))
        .route("/api/addons/{name}/install", post(post_install))
        .route("/api/addons/{name}/update", post(post_update))
}

async fn get_installed(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    let of_worker = app.clone();
    let read = move || Ok::<_, Error>(installed(&of_worker));
    Ok(Json(app.workers.run("addons", LIMIT, read).await?))
}

async fn get_available(State(app): State<App>) -> Result<Json<Value>> {
    let of_worker = app.clone();
    let list = move || available(&of_worker, LIST);
    Ok(Json(app.workers.run("addon command", LIST + MARGIN, list).await?))
}

#[derive(Deserialize)]
struct News {
    event: String,
    #[serde(default)]
    data: Map<String, Value>,
}

/// How an addon speaks to the TV: `rom_uploaded`, for example.
async fn post_news(State(app): State<App>, JsonBody(news): JsonBody<News>) -> Result<Json<Value>> {
    let News { event: name, data } = news;
    // A `:` is in every name of GameCore: an addon could otherwise say that the game has ended.
    if name.is_empty() || name.chars().count() > LONGEST_EVENT || name.contains(':') {
        return Err(Error::bad_request("invalid event name"));
    }
    log::info!("news of an addon: {}", one_line(&name));
    app.events.send(&Event::Addon { name, data: data.into() });
    Ok(Json(json!({"ok": true})))
}

async fn post_install(State(app): State<App>, Path(name): Path<String>) -> Result<Json<Value>> {
    begin(&app, "install", name)
}

async fn post_update(State(app): State<App>, Path(name): Path<String>) -> Result<Json<Value>> {
    begin(&app, "update", name)
}

async fn delete_addon(State(app): State<App>, Path(name): Path<String>) -> Result<Json<Value>> {
    begin(&app, "remove", name)
}

fn begin(app: &App, action: &'static str, name: String) -> Result<Json<Value>> {
    let message = format!("{action} {name} started");
    start(app, action, name)?;
    Ok(Json(json!({"ok": true, "message": message})))
}
