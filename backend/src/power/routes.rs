use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/power/state", get(not_ready))
        .route("/api/power/close", post(not_ready))
        .route("/api/power/close-games", post(not_ready))
        .route("/api/power/rest", post(not_ready))
        .route("/api/standby", get(not_ready))
        .route("/api/standby/config", post(not_ready))
        .route("/api/standby/dark", post(not_ready))
        .route("/api/standby/desktop", post(not_ready))
        .route("/api/standby/exit", post(not_ready))
}
