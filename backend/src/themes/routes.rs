use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{SDK_VERSION, active, choose, manifest};
use crate::{
    App,
    foundation::{Error, errors::Result},
    profiles,
    server::JsonBody,
};

/// Some small files, on a disk that may have to wake.
const LIMIT: Duration = Duration::from_secs(20);

pub fn routes() -> Router<App> {
    Router::new().route("/api/themes", get(get_themes)).route("/api/themes/active", post(post_active))
}

async fn get_themes(State(app): State<App>) -> Result<Json<Value>> {
    let of_worker = app.clone();
    let read = move || {
        let themes = manifest::list(&of_worker.paths.themes());
        let answer = json!({"sdk_version": SDK_VERSION, "active": active(&of_worker), "themes": themes});
        Ok::<_, Error>(answer)
    };
    Ok(Json(app.workers.run("themes", LIMIT, read).await?))
}

#[derive(Deserialize)]
struct Chosen {
    /// `null`: the built-in look.
    #[serde(default)]
    id: Option<String>,
}

async fn post_active(State(app): State<App>, JsonBody(chosen): JsonBody<Chosen>) -> Result<Json<Value>> {
    let (of_worker, id) = (app.clone(), chosen.id.clone());
    let put_on = move || {
        choose(&of_worker, id.as_deref())?;
        // Chosen by whoever plays: their profile wears it from now on.
        profiles::remember_theme(&of_worker, id.as_deref())
    };
    app.workers.run("themes", LIMIT, put_on).await?;
    Ok(Json(json!({"ok": true, "active": chosen.id})))
}
