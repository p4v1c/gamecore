use axum::{
    Json, Router,
    extract::State,
    routing::{delete, get, post},
};
use platform::BluetoothDevice;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{SCAN, connect, disconnect, forget, pair, paired, parse, scan};
use crate::{
    App,
    foundation::errors::Result,
    server::{JsonBody, Path},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/bluetooth/devices", get(get_devices))
        .route("/api/settings/bluetooth/devices/{mac}", delete(delete_device))
        .route("/api/settings/bluetooth/scan", post(post_scan))
        .route("/api/settings/bluetooth/pair", post(post_pair))
        .route("/api/settings/bluetooth/connect", post(post_connect))
        .route("/api/settings/bluetooth/disconnect", post(post_disconnect))
}

fn rows(devices: Vec<BluetoothDevice>) -> Value {
    let row = |device: BluetoothDevice| {
        json!({"mac": device.address.as_str(), "name": device.name, "connected": device.is_connected,
            "paired": device.is_paired})
    };
    devices.into_iter().map(row).collect()
}

async fn get_devices(State(app): State<App>) -> Json<Value> {
    Json(rows(paired(&app).await))
}

async fn post_scan(State(app): State<App>) -> Json<Value> {
    let seconds = SCAN.as_secs();
    Json(match scan(&app).await {
        Some(found) => json!({"ok": true, "found": rows(found), "seconds": seconds}),
        None => json!({"ok": true, "found": [], "seconds": seconds, "adapter": false}),
    })
}

#[derive(Deserialize)]
struct Device {
    mac: String,
}

async fn post_pair(State(app): State<App>, JsonBody(body): JsonBody<Device>) -> Result<Json<Value>> {
    let done = pair(&app, parse(&body.mac)?).await.map(|is_connected| {
        if is_connected { "Paired and connected" } else { "Paired. Switch the device on to connect it" }
    });
    Ok(answer(done))
}

async fn post_connect(State(app): State<App>, JsonBody(body): JsonBody<Device>) -> Result<Json<Value>> {
    Ok(answer(connect(&app, parse(&body.mac)?).await.map(|()| "Connected")))
}

async fn post_disconnect(State(app): State<App>, JsonBody(body): JsonBody<Device>) -> Result<Json<Value>> {
    Ok(answer(disconnect(&app, parse(&body.mac)?).await.map(|()| "Disconnected")))
}

async fn delete_device(State(app): State<App>, Path(mac): Path<String>) -> Result<Json<Value>> {
    Ok(answer(forget(&app, parse(&mac)?).await.map(|()| "Forgotten. Pair it again to reconnect")))
}

/// A 200 for a refusal too, as this page has always read it.
fn answer(outcome: std::result::Result<&str, String>) -> Json<Value> {
    Json(match outcome {
        Ok(message) => json!({"ok": true, "message": message}),
        Err(message) => json!({"ok": false, "message": message}),
    })
}
