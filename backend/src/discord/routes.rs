use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/discord", get(not_ready))
        .route("/api/discord/config", post(not_ready))
        .route("/api/discord/open", post(not_ready))
}
