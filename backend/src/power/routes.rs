use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{
    lock, rest,
    settings::{Change, Settings},
    standby,
};
use crate::{App, foundation::errors::Result, server::JsonBody};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/power/state", get(state))
        .route("/api/power/close", post(close))
        .route("/api/power/close-games", post(close))
        .route("/api/power/rest", post(rest_now))
        .route("/api/power/shutdown", post(shut_down))
        .route("/api/power/reboot", post(reboot))
        .route("/api/standby", get(standby_state))
        .route("/api/standby/config", post(configure))
        .route("/api/standby/dark", post(dark))
        .route("/api/standby/desktop", post(desktop))
        .route("/api/standby/exit", post(exit))
}

async fn state(State(app): State<App>) -> Json<Value> {
    let rest = lock(&app.power.rest);
    let (resting, resumes, sleeping) = (rest.is_resting, rest.resumes, rest.is_sleeping);
    Json(json!({"resting": resting, "resumes": resumes, "sleeping": sleeping}))
}

#[derive(Default, Deserialize)]
struct Close {
    /// GameCore stops next.
    #[serde(default)]
    leaving: bool,
}

/// One route under its two old names, with the answer of both.
async fn close(State(app): State<App>, JsonBody(body): JsonBody<Option<Close>>) -> Result<Json<Value>> {
    let survivors = rest::close(&app, body.unwrap_or_default().leaving).await?;
    Ok(Json(json!({"forced": survivors.len(), "survivors": survivors})))
}

async fn rest_now(State(app): State<App>) -> Result<Json<Value>> {
    let forced = rest::rest(&app).await?;
    Ok(Json(json!({"ok": true, "forced": forced})))
}

async fn shut_down(State(app): State<App>) -> Result<Json<Value>> {
    rest::turn_off(&app, false).await?;
    Ok(ok())
}

async fn reboot(State(app): State<App>) -> Result<Json<Value>> {
    rest::turn_off(&app, true).await?;
    Ok(ok())
}

async fn standby_state(State(app): State<App>) -> Result<Json<Value>> {
    let settings = standby::settings(&app).await?;
    Ok(Json(with(&settings, "state", json!(standby::stage(&app)))))
}

async fn configure(State(app): State<App>, JsonBody(asked): JsonBody<Change>) -> Result<Json<Value>> {
    let saved = standby::change_settings(&app, asked).await?;
    Ok(Json(with(&saved, "ok", true.into())))
}

/// The four values, and one more.
fn with(settings: &Settings, name: &str, value: Value) -> Value {
    let mut answer = Map::from_iter([(name.to_owned(), value)]);
    settings.write(&mut answer);
    Value::Object(answer)
}

/// The interface is black: the screen may go off.
async fn dark(State(app): State<App>) -> Json<Value> {
    standby::interface_is_dark(&app);
    ok()
}

#[derive(Deserialize)]
struct Desktop {
    active: bool,
}

async fn desktop(State(app): State<App>, JsonBody(body): JsonBody<Desktop>) -> Result<Json<Value>> {
    if body.active {
        rest::go_to_desktop(&app).await?;
    } else {
        rest::come_back(&app).await;
    }
    Ok(ok())
}

async fn exit(State(app): State<App>) -> Json<Value> {
    standby::exit(&app).await;
    ok()
}

fn ok() -> Json<Value> {
    Json(json!({"ok": true}))
}
