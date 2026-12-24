use axum::{
    Json, Router,
    extract::State,
    response::Html,
    routing::{get, post},
};
use serde_json::{Value, json};

use super::{Answer, DEMO_PATH, Demo, Reach, announce, demo, open, probe};
use crate::{
    App,
    foundation::errors::{Error, Result},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/settings/wifi/portal", get(get_portal))
        .route("/api/settings/wifi/portal/open", post(post_open))
        .route("/api/settings/wifi/portal/simulate", post(post_simulate))
        .route("/api/settings/wifi/portal/demo", get(get_demo).post(post_demo))
}

/// The browser asks this until the player has signed in.
async fn get_portal(State(app): State<App>) -> Json<Answer> {
    Json(probe(&app).await)
}

async fn post_open(State(app): State<App>) -> Result<Json<Value>> {
    let state = open(&app).await?;
    Ok(Json(json!({"ok": state == Reach::Portal, "state": state})))
}

async fn post_simulate(State(app): State<App>) -> Json<Answer> {
    *app.settings.portal.demo() = Demo::Shown;
    Json(announce(&app, "GameCore demo Wi-Fi").await)
}

async fn get_demo(State(app): State<App>) -> Result<Html<String>> {
    if *app.settings.portal.demo() != Demo::Shown {
        return Err(Error::not_found("Not Found"));
    }
    Ok(Html(demo::PAGE.trim_end().replace("{action}", DEMO_PATH)))
}

async fn post_demo(State(app): State<App>) -> Result<Html<&'static str>> {
    let mut demo = app.settings.portal.demo();
    if *demo != Demo::Shown {
        return Err(Error::not_found("Not Found"));
    }
    *demo = Demo::Accepted;
    Ok(Html(demo::DONE.trim_end()))
}
