use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/overlays/resolve/{system_id}", get(not_ready))
        .route("/api/overlays/choices/{system_id}", get(not_ready).put(not_ready))
        .route("/api/overlays/measured/{system_id}", post(not_ready))
        .route("/api/overlays/packs/{system_id}", post(not_ready))
        .route("/api/overlays/{system_id}", get(not_ready).post(not_ready).delete(not_ready))
        .route("/api/overlays/{system_id}/slots", get(not_ready))
        .route("/api/overlays/{system_id}/consoles/{console_id}", post(not_ready).delete(not_ready))
}
