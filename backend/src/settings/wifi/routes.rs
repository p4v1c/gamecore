use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use platform::{AccessPoint, JoinError};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Status, band_of, join, leave, networks, set_radio, status, why_not_joined};
use crate::{App, foundation::errors::Result, server::JsonBody};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/wifi/status", get(get_status))
        .route("/api/settings/wifi/details", get(get_details))
        .route("/api/settings/wifi/networks", get(get_networks))
        .route("/api/settings/wifi/connect", post(post_connect).delete(delete_connect))
        .route("/api/settings/wifi/radio", post(post_radio))
}

async fn get_networks(State(app): State<App>) -> Json<Value> {
    let row = |network: AccessPoint| {
        json!({"ssid": network.ssid, "signal": network.signal, "secured": !network.security.is_empty(),
            "connected": network.is_connected})
    };
    Json(networks(&app, true).await.into_iter().map(row).collect())
}

/// Apart from the list, whose shape the themes read.
async fn get_details(State(app): State<App>) -> Json<Value> {
    let row = |network: AccessPoint| {
        let security = if network.security.is_empty() { "Open" } else { &network.security };
        json!({"ssid": network.ssid, "security": security, "channel": network.channel,
            "band": band_of(network.frequency_mhz), "rate": network.rate})
    };
    Json(networks(&app, false).await.into_iter().map(row).collect())
}

async fn get_status(State(app): State<App>) -> Json<Status> {
    Json(status(&app).await)
}

#[derive(Deserialize)]
struct Join {
    ssid: String,
    #[serde(default)]
    password: String,
}

/// A 200 for a refusal too, as this page has always read it.
async fn post_connect(State(app): State<App>, JsonBody(body): JsonBody<Join>) -> Json<Value> {
    Json(match join(&app, body.ssid, body.password).await {
        Ok(()) => json!({"ok": true, "wrong_password": false}),
        Err(error) => json!({"ok": false, "wrong_password": error == JoinError::WrongPassword,
            "error": why_not_joined(&error)}),
    })
}

async fn delete_connect(State(app): State<App>) -> Json<Value> {
    let why = leave(&app).await.err().map(|error| error.words());
    Json(json!({"ok": why.is_none(), "error": why.unwrap_or_default()}))
}

#[derive(Deserialize)]
struct Radio {
    enabled: bool,
}

async fn post_radio(State(app): State<App>, JsonBody(body): JsonBody<Radio>) -> Result<Json<Value>> {
    Ok(Json(json!({"enabled": set_radio(&app, body.enabled).await?})))
}
