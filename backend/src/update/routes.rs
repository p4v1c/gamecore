use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/update/check", get(not_ready))
        .route("/api/update/status", get(not_ready))
        .route("/api/update/apply", post(not_ready))
}
