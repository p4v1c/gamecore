use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/systems", get(not_ready))
        .route("/api/systems/{system_id}", get(not_ready))
        .route("/api/systems/{system_id}/games", get(not_ready))
        .route("/api/systems/{system_id}/art/{name}", get(not_ready))
        .route("/api/storage/volumes", get(not_ready))
        .route("/api/storage/mount", post(not_ready))
        .route("/api/storage/unmount", post(not_ready))
        .route("/assets/logos/{filename}", get(not_ready))
}
