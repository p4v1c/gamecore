use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use platform::DisplayMode;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{REVERT_AFTER, SCALES, change, confirm, is_pending, revert, scale, set_scale, state};
use crate::{App, foundation::errors::Result, server::JsonBody};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/display", get(get_display))
        .route("/api/settings/display/scale", get(get_scale).post(post_scale))
        .route("/api/settings/display/mode", post(post_mode))
        .route("/api/settings/display/confirm", post(post_confirm))
        .route("/api/settings/display/revert", post(post_revert))
}

async fn get_display(State(app): State<App>) -> Json<Value> {
    let state = state(&app).await;
    let row = |mode: &DisplayMode| json!({"width": mode.width, "height": mode.height, "rate": mode.rate});
    let modes = state.iter().flat_map(|state| &state.modes);
    Json(json!({
        "output": state.as_ref().map_or("", |state| &state.output),
        "modes": modes.map(row).collect::<Vec<_>>(),
        "current": state.as_ref().and_then(|state| state.current.as_ref()).map(row),
        "backend": state.as_ref().map_or("", |state| state.tool),
        "pending": is_pending(&app).await,
        "revert_secs": REVERT_AFTER.as_secs(),
    }))
}

#[derive(Deserialize)]
struct Mode {
    width: u32,
    height: u32,
    rate: f64,
}

/// On a task of its own: a page that leaves drops its request, and must not leave a change half done.
async fn to_the_end<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    tokio::spawn(work).await?
}

async fn post_mode(State(app): State<App>, JsonBody(body): JsonBody<Mode>) -> Result<Json<Value>> {
    let work = async move { change(&app, body.width, body.height, body.rate).await };
    let changed = to_the_end(work).await?;
    Ok(Json(json!({"ok": true, "changed": changed, "revert_secs": REVERT_AFTER.as_secs()})))
}

async fn post_confirm(State(app): State<App>) -> Result<Json<Value>> {
    let confirmed = to_the_end(async move { confirm(&app).await }).await?;
    Ok(Json(json!({"ok": true, "confirmed": confirmed})))
}

async fn post_revert(State(app): State<App>) -> Result<Json<Value>> {
    let reverted = to_the_end(async move { revert(&app).await }).await?;
    Ok(Json(json!({"ok": true, "reverted": reverted})))
}

async fn get_scale(State(app): State<App>) -> Result<Json<Value>> {
    Ok(Json(json!({"scale": scale(&app).await?, "choices": SCALES})))
}

#[derive(Deserialize)]
struct Scale {
    scale: f64,
}

async fn post_scale(State(app): State<App>, JsonBody(body): JsonBody<Scale>) -> Result<Json<Value>> {
    set_scale(&app, body.scale).await?;
    Ok(Json(json!({"ok": true, "scale": body.scale})))
}
