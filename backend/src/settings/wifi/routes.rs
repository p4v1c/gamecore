use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/wifi/status", get(not_ready))
        .route("/api/settings/wifi/details", get(not_ready))
        .route("/api/settings/wifi/networks", get(not_ready))
        .route("/api/settings/wifi/connect", post(not_ready).delete(not_ready))
        .route("/api/settings/wifi/radio", post(not_ready))
}
