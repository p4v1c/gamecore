use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/display", get(not_ready))
        .route("/api/settings/display/scale", get(not_ready).post(not_ready))
        .route("/api/settings/display/mode", post(not_ready))
        .route("/api/settings/display/confirm", post(not_ready))
        .route("/api/settings/display/revert", post(not_ready))
}
