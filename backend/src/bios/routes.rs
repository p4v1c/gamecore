use std::{collections::BTreeSet, sync::PoisonError, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    check::{self, Console},
    place::Outcome,
    watch::{Memory, memory_file},
};
use crate::{
    App,
    foundation::{Error, errors::Result},
    packs,
    server::JsonBody,
};

/// The first time, the files of every console are hashed.
const LIMIT: Duration = Duration::from_secs(60);

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/bios", get(consoles))
        .route("/api/bios/folder", get(folder))
        .route("/api/bios/folder/use", post(use_dropped))
}

/// Also the consoles that are not on the grid: the page keeps those that are.
async fn consoles(State(app): State<App>) -> Result<Json<Vec<Console>>> {
    let of_worker = app.clone();
    let work = move || {
        let app = &of_worker;
        let packs: Vec<_> = packs::every_pack(app)?.into_iter().map(|listed| listed.pack).collect();
        let live: BTreeSet<String> = packs::tiles(app)
            .map(|tiles| tiles.iter().map(|tile| tile.id.as_str().to_owned()).collect())
            .unwrap_or_default();
        Ok::<_, Error>(check::report(app, &packs, &|id| live.contains(id.as_str())))
    };
    app.workers.run("the system files", LIMIT, work).await.map(Json)
}

async fn folder(State(app): State<App>) -> Result<Json<Value>> {
    let of_worker = app.clone();
    let read = move || Ok::<_, Error>(Memory::read(&memory_file(&of_worker)));
    let memory = app.workers.run("the system files", LIMIT, read).await?;
    Ok(Json(json!({
        "path": app.paths.bios(),
        "rows": memory.rows,
        "installing": app.bios.folder.installing(),
    })))
}

#[derive(Deserialize)]
struct Chosen {
    file: String,
}

/// Puts this dropped file in place of the one there, at the next look.
async fn use_dropped(State(app): State<App>, JsonBody(body): JsonBody<Chosen>) -> Result<Json<Value>> {
    let of_worker = app.clone();
    let choose = move || {
        let rows = Memory::read(&memory_file(&of_worker)).rows;
        if !rows.iter().any(|row| row.file == body.file && row.outcome == Outcome::Kept) {
            return Err(Error::not_found("This file is not waiting for a choice."));
        }
        let mut chosen = of_worker.bios.folder.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.insert(body.file);
        Ok(())
    };
    app.workers.run("the system files", LIMIT, choose).await?;
    Ok(Json(json!({"ok": true})))
}
