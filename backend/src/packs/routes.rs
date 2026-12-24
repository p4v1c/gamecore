use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/catalog/ota/status", get(not_ready))
        .route("/api/catalog/ota/refresh", post(not_ready))
}
