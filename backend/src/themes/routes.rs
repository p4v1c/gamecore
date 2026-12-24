use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new().route("/api/themes", get(not_ready)).route("/api/themes/active", post(not_ready))
}
