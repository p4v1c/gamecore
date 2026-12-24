use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/bios", get(not_ready))
        .route("/api/bios/folder", get(not_ready))
        .route("/api/bios/folder/use", post(not_ready))
}
