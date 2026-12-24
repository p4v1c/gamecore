use axum::{
    Router,
    routing::{delete, get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/gc/addons", get(not_ready))
        .route("/api/addons", get(not_ready))
        .route("/api/addons/available", get(not_ready))
        .route("/api/addons/notify", post(not_ready))
        .route("/api/addons/{name}", delete(not_ready))
        .route("/api/addons/{name}/install", post(not_ready))
        .route("/api/addons/{name}/update", post(not_ready))
}
