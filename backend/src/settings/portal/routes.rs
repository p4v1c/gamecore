use axum::{
    Router,
    routing::{get, post},
};

use crate::{App, server::not_ready};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/wifi/portal", get(not_ready))
        .route("/api/settings/wifi/portal/open", post(not_ready))
        .route("/api/settings/wifi/portal/simulate", post(not_ready))
        .route("/api/settings/wifi/portal/demo", get(not_ready).post(not_ready))
}
