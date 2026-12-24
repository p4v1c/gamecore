//! `POST /api/dev/<event>`: makes something happen on the fake PC. Not in a release.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use platform::fake::Controls;
use serde_json::{Value, json};

use super::{JsonBody, Path};
use crate::{
    App,
    foundation::{Error, errors::Result},
};

pub fn routes() -> Router<App> {
    Router::new().route("/api/dev", get(describe)).route("/api/dev/{event}", post(happen))
}

fn controls(app: &App) -> Result<&Controls> {
    app.machine.fake.as_deref().ok_or_else(|| Error::not_found("This is a real PC."))
}

/// What can happen, with an example of the body each event takes, and what the PC was asked so far.
async fn describe(State(app): State<App>) -> Result<Json<Value>> {
    let controls = controls(&app)?;
    Ok(Json(json!({"events": controls.events(), "calls": controls.calls()})))
}

async fn happen(
    State(app): State<App>,
    Path(event): Path<String>,
    JsonBody(body): JsonBody<Value>,
) -> Result<Json<Value>> {
    match controls(&app)?.happen(&event, &body) {
        Ok(()) => Ok(Json(json!({"ok": true}))),
        Err(platform::Error::Unavailable) => Err(Error::not_found("GET /api/dev lists the events."))?,
        Err(error) => Err(Error::bad_request(error.to_string())),
    }
}
