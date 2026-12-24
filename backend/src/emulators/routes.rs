use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/catalog", get(not_ready))
        .route("/api/catalog/busy", get(not_ready))
        .route("/api/catalog/{pack_id}/install", post(not_ready))
        .route("/api/catalog/{pack_id}/reconfigure", post(not_ready))
        .route("/api/catalog/{pack_id}/remove", post(not_ready))
}
