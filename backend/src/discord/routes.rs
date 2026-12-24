use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::Value;

use super::{screen, state, switches, to_its_end};
use crate::{App, foundation::errors::Result, server::JsonBody};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/discord", get(get_state))
        .route("/api/discord/config", post(post_config))
        .route("/api/discord/open", post(post_open))
}

async fn get_state(State(app): State<App>) -> Json<Value> {
    switches::read(&app).await;
    Json(state(&app))
}

#[derive(Deserialize)]
struct Config {
    enabled: bool,
}

async fn post_config(State(app): State<App>, JsonBody(body): JsonBody<Config>) -> Result<Json<Value>> {
    to_its_end(async move { screen::set_enabled(&app, body.enabled).await.map(Json) }).await?
}

/// Answers once Discord is on the screen, or with why it is not.
async fn post_open(State(app): State<App>) -> Result<Json<Value>> {
    to_its_end(async move { screen::show(&app, screen::SHOW).await.map(Json) }).await?
}
