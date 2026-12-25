use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    choose_output, level, outputs,
    programs::{self, Program},
    set_volume,
};
use crate::{
    App,
    foundation::{Error, errors::Result},
    server::JsonBody,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/audio", get(get_level))
        .route("/api/settings/audio/sinks", get(get_outputs))
        .route("/api/settings/audio/volume", post(post_volume))
        .route("/api/settings/audio/sink", post(post_output))
        .route("/api/settings/audio/apps", get(get_programs))
        .route("/api/settings/audio/app", post(post_program))
}

async fn get_level(State(app): State<App>) -> Json<Value> {
    let level = level(&app).await;
    Json(json!({"volume": level.percent, "muted": level.muted}))
}

async fn get_outputs(State(app): State<App>) -> Json<Value> {
    let rows = outputs(&app).await.into_iter();
    let row = |output: platform::AudioOutput| json!({"id": output.id, "name": output.name, "default": output.is_default});
    Json(rows.map(row).collect())
}

#[derive(Deserialize)]
struct Volume {
    volume: i64,
}

async fn post_volume(State(app): State<App>, JsonBody(body): JsonBody<Volume>) -> Json<Value> {
    match set_volume(&app, body.volume).await {
        Ok(volume) => Json(json!({"ok": true, "volume": volume})),
        Err(error) => refusal(&error),
    }
}

#[derive(Deserialize)]
struct Output {
    sink: String,
}

async fn post_output(State(app): State<App>, JsonBody(body): JsonBody<Output>) -> Json<Value> {
    match choose_output(&app, body.sink).await {
        Ok(()) => Json(json!({"ok": true})),
        Err(error) => refusal(&error),
    }
}

async fn get_programs(State(app): State<App>) -> Result<Json<Vec<Program>>> {
    programs::list(&app).await.map(Json)
}

#[derive(Deserialize)]
struct ProgramLevel {
    /// An `id` of the list.
    app: String,
    volume: Option<i64>,
    muted: Option<bool>,
}

async fn post_program(State(app): State<App>, JsonBody(body): JsonBody<ProgramLevel>) -> Result<Json<Value>> {
    programs::set(&app, body.app, body.volume, body.muted).await?;
    Ok(Json(json!({"ok": true})))
}

/// A 200, as this page has always read it.
fn refusal(error: &Error) -> Json<Value> {
    log::warn!("the sound was not changed: {}", error.words());
    Json(json!({"ok": false, "error": error.words()}))
}
