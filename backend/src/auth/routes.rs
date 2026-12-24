use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/login", get(not_ready))
        .route("/api/auth/tls-ask", get(not_ready))
        .route("/api/auth/verify", get(not_ready))
        .route("/api/auth/change-password", post(not_ready))
        .route("/api/auth/login", post(not_ready))
        .route("/api/auth/logout", post(not_ready))
}
