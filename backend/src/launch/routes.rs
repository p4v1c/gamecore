use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Why, detached, end, pipeline, session, switching, window};
use crate::{
    App,
    foundation::{RunId, SystemId, errors::Result},
    server::JsonBody,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/games/session", get(|State(app): State<App>| async move { Json(session(&app)) }))
        .route("/api/games/launch", post(launch))
        .route("/api/games/kill", post(kill))
        .route("/api/games/background", post(background))
        .route("/api/games/foreground", post(foreground))
        .route("/api/games/interface", post(interface))
}

#[derive(Deserialize)]
struct Game {
    system_id: String,
    #[serde(default)]
    rom_path: String,
    #[serde(default)]
    game_key: String,
}

async fn launch(State(app): State<App>, JsonBody(game): JsonBody<Game>) -> Result<Json<Value>> {
    let system = SystemId::parse(&game.system_id);
    let of_task = app.clone();
    let launched =
        detached(
            async move { pipeline::launch(&of_task, system.as_ref(), &game.rom_path, &game.game_key).await },
        );
    let launched = launched.await?;
    let mut answer = json!({"game_key": launched.game.game_key, "resumed": launched.is_resumed});
    if launched.is_resumed {
        // The fields of the session count over those above, as they are the same game.
        merge(&mut answer, json!(session(&app)));
    }
    Ok(ok(answer))
}

/// One session, or without a number the one on the screen.
#[derive(Default, Deserialize)]
struct Named {
    #[serde(default)]
    session: Option<RunId>,
}

/// Closing nothing is done too.
async fn kill(State(app): State<App>, JsonBody(named): JsonBody<Option<Named>>) -> Result<Json<Value>> {
    let sessions = &app.launch.sessions;
    let run = named.unwrap_or_default().session.or_else(|| {
        let front = sessions.front().or_else(|| sessions.suspended().first().cloned());
        front.map(|session| session.run)
    });
    if let Some(run) = run {
        end(&app, run, Why::Closed).await?;
    }
    Ok(ok(json!({})))
}

async fn background(State(app): State<App>) -> Result<Json<Value>> {
    super::suspend(&app).await?;
    Ok(ok(json!(session(&app))))
}

async fn foreground(State(app): State<App>, JsonBody(named): JsonBody<Option<Named>>) -> Result<Json<Value>> {
    let (of_task, run) = (app.clone(), named.unwrap_or_default().session);
    detached(async move { switching::resume(&of_task, run).await }).await?;
    Ok(ok(json!(session(&app))))
}

/// `ok`: a window was asked to come to the front.
async fn interface(State(app): State<App>) -> Json<Value> {
    Json(json!({"ok": window::give_front(&app).await}))
}

fn ok(mut answer: Value) -> Json<Value> {
    merge(&mut answer, json!({"ok": true}));
    Json(answer)
}

fn merge(answer: &mut Value, more: Value) {
    if let (Value::Object(answer), Value::Object(more)) = (answer, more) {
        answer.extend(more);
    }
}
