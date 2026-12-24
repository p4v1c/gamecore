use axum::{
    Router,
    routing::{delete, get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/bluetooth/devices", get(not_ready))
        .route("/api/settings/bluetooth/devices/{mac}", delete(not_ready))
        .route("/api/settings/bluetooth/scan", post(not_ready))
        .route("/api/settings/bluetooth/pair", post(not_ready))
        .route("/api/settings/bluetooth/connect", post(not_ready))
        .route("/api/settings/bluetooth/disconnect", post(not_ready))
}
