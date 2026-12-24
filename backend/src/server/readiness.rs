//! `GET /api/ready`: whether the interface may be shown. Spec 01 §2.3.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};

use crate::App;

pub fn routes() -> Router<App> {
    Router::new().route("/api/ready", get(ready))
}

async fn ready(State(app): State<App>) -> Response {
    let (is_ready, body) = app.boot.report();
    let status = if is_ready { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (status, Json(body)).into_response()
}
