use axum::{
    Router,
    routing::{any, get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/controllers/autoconfig", get(not_ready).post(not_ready))
        .route("/api/controllers/devices", get(not_ready))
        .route("/api/controllers/pads", get(not_ready))
        .route("/api/controllers/mapping/saved", get(not_ready))
        .route("/api/controllers/mapping/start", post(not_ready))
        .route("/api/controllers/mapping/commit", post(not_ready))
        .route("/api/controllers/mapping/cancel", post(not_ready))
        .route("/api/controllers/mapping/forget", post(not_ready))
        .route("/api/ws/controllers/mapping", any(not_ready))
}
