use axum::{Json, Router, extract::State, routing::get};
use serde_json::Value;

use super::info;
use crate::{App, foundation::errors::Result};

pub fn routes() -> Router<App> {
    Router::new().route("/api/sysinfo", get(sysinfo))
}

async fn sysinfo(State(app): State<App>) -> Result<Json<Value>> {
    info::describe(&app).await.map(Json)
}
