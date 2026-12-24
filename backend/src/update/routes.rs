use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde_json::{Value, json};

use super::{check, run};
use crate::{
    App,
    foundation::{errors::Result, url::Url},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/update/check", get(check))
        .route("/api/update/status", get(status))
        .route("/api/update/apply", post(apply))
}

async fn check(State(app): State<App>) -> Result<Json<check::Answer>> {
    check::newest(&app, Url::new(check::LATEST)).await.map(Json)
}

async fn status(State(app): State<App>) -> Result<Json<run::Status>> {
    run::status(&app).await.map(Json)
}

async fn apply(State(app): State<App>) -> Result<Json<Value>> {
    run::start(&app)?;
    Ok(Json(json!({"ok": true, "message": "Update started"})))
}
