use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new().route("/api/logs", get(not_ready).delete(not_ready)).route("/api/logs/ui", post(not_ready))
}
