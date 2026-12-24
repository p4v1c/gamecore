use axum::{
    Router,
    routing::{delete, get, patch, post, put},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/profiles", get(not_ready).post(not_ready))
        .route("/api/profiles/active", get(not_ready).put(not_ready))
        .route("/api/profiles/auto-login", put(not_ready))
        .route("/api/profiles/{profile_id}", patch(not_ready).delete(not_ready))
        .route("/api/profiles/{profile_id}/controllers", post(not_ready))
        .route("/api/profiles/{profile_id}/controllers/{controller_id}", delete(not_ready))
        .route("/api/playtime", get(not_ready))
        .route("/api/playtime/system/{system_id}", get(not_ready))
        .route("/api/playtime/game/{*game_key}", get(not_ready))
        .route("/api/pergame/{system_id}", get(not_ready))
        .route("/api/pergame/{system_id}/open", post(not_ready))
        .route("/api/pergame/{system_id}/profile", post(not_ready))
}
