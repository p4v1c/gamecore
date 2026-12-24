use axum::{Router, routing::get};

use crate::{App, server::not_ready};

/// `{*rest}` is a game, or a game followed by `/media/<type>`: a wildcard can only end a path.
pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/covers/{system_id}/{*filename}", get(not_ready))
        .route("/api/media/{system_id}/{*rest}", get(not_ready))
        .route("/api/metadata/{system_id}/{*filename}", get(not_ready))
        .route("/api/standby/videos", get(not_ready))
}
