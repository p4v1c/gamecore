use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde_json::{Value, json};

use super::{
    commands::{self, Row},
    queue::{self, Action},
};
use crate::{
    App,
    foundation::{Error, PackId, errors::Result},
    server::Path,
};

/// Asks Flatpak and pacman about each program.
const LIST_LIMIT: Duration = Duration::from_secs(30);

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/catalog", get(list))
        .route("/api/catalog/busy", get(busy))
        .route("/api/catalog/{pack_id}/install", post(install))
        .route("/api/catalog/{pack_id}/reconfigure", post(reconfigure))
        .route("/api/catalog/{pack_id}/remove", post(remove))
}

async fn list(State(app): State<App>) -> Result<Json<Vec<Row>>> {
    let of_worker = app.clone();
    app.workers.run("the catalogue", LIST_LIMIT, move || commands::list(&of_worker)).await.map(Json)
}

async fn busy(State(app): State<App>) -> Json<Value> {
    Json(json!({"busy": app.emulators.queue.is_busy()}))
}

async fn install(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    start(&app, Action::Install, &id).await
}

async fn reconfigure(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    start(&app, Action::Reconfigure, &id).await
}

async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    start(&app, Action::Remove, &id).await
}

/// Only what the catalogue has: there is no "install this address".
async fn start(app: &App, action: Action, id: &str) -> Result<Json<Value>> {
    let id = PackId::parse(id).ok_or_else(|| Error::bad_request("invalid pack id"))?;
    let message = format!("{} {id} started", action.name());
    queue::start(app, action, id).await?;
    Ok(Json(json!({"ok": true, "message": message})))
}
