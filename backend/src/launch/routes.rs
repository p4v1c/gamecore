use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/games/session", get(not_ready))
        .route("/api/games/launch", post(not_ready))
        .route("/api/games/kill", post(not_ready))
        .route("/api/games/background", post(not_ready))
        .route("/api/games/foreground", post(not_ready))
        .route("/api/games/interface", post(not_ready))
}
