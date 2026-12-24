use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};

use super::ota;
use crate::{
    App,
    foundation::{errors::Result, worker::Slow},
};

const LOOK: Duration = Duration::from_secs(5);
/// Longer than the download may take.
const REFRESH: Duration = Duration::from_secs(45);

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/catalog/ota/status", get(status))
        .route("/api/catalog/ota/refresh", post(refresh))
}

async fn status(State(app): State<App>) -> Result<Json<ota::Status>> {
    let of_worker = app.clone();
    app.workers.run("packs", LOOK, move || Result::Ok(ota::status(&of_worker))).await.map(Json)
}

async fn refresh(State(app): State<App>) -> Result<Json<ota::Summary>> {
    let of_worker = app.clone();
    app.workers.run_slow(Slow::Downloads, REFRESH, move || ota::refresh(&of_worker)).await.map(Json)
}
