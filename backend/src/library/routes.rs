use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Game, disks, games, grid, pictures};
use crate::{
    App,
    foundation::{Error, errors::Result},
    packs,
    server::{
        JsonBody, Path, Query,
        static_files::{self, Cache},
    },
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/systems", get(get_systems))
        .route("/api/systems/{system_id}", get(get_system))
        .route("/api/systems/{system_id}/games", get(get_games))
        .route("/api/systems/{system_id}/art/{name}", get(get_picture))
        .route("/api/games", get(get_every_game))
        .route("/api/storage/volumes", get(get_disks))
        .route("/api/storage/mount", post(post_mount))
        .route("/api/storage/unmount", post(post_unmount))
        .route("/assets/logos/{filename}", get(get_logo))
}

async fn get_systems(State(app): State<App>) -> Result<Json<Vec<grid::Row>>> {
    grid::rows(&app).await.map(Json)
}

async fn get_system(State(app): State<App>, Path(id): Path<String>) -> Result<Json<grid::Row>> {
    grid::one_row(&app, id).await.map(Json)
}

async fn get_games(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Vec<Game>>> {
    let of_worker = app.clone();
    let list = move || Ok::<_, Error>(games::list(&of_worker, &grid::tile(&of_worker, &id)?).to_vec());
    app.workers.run(grid::GAMES, grid::LIMIT, list).await.map(Json)
}

#[derive(Deserialize)]
struct WhichGames {
    systems: String,
}

async fn get_every_game(
    State(app): State<App>,
    Query(which): Query<WhichGames>,
) -> Result<Json<Vec<grid::FoundGame>>> {
    if which.systems != "all" {
        return Err(Error::invalid("systems: only \"all\" is known"));
    }
    let of_worker = app.clone();
    let list = move || Ok::<_, Error>(grid::every_game(&of_worker, &packs::tiles(&of_worker)?));
    app.workers.run(grid::GAMES, grid::LIMIT, list).await.map(Json)
}

async fn get_picture(
    State(app): State<App>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let of_worker = app.clone();
    let find = move || {
        let unknown = || Error::not_found("No such picture");
        let tile = match grid::tile(&of_worker, &id) {
            Err(Error::Refused { status, .. }) if status == axum::http::StatusCode::NOT_FOUND => {
                return Err(unknown());
            }
            answer => answer?,
        };
        let mut pictures = pictures::pictures(&of_worker.paths, tile.id.as_str());
        pictures.remove(&name.to_lowercase()).ok_or_else(unknown)
    };
    let picture = app.workers.run("library", grid::LIMIT, find).await?;
    Ok(static_files::send(picture, Cache::Ask, &headers).await)
}

/// A corrected logo comes with an update under the same name: never kept without asking.
async fn get_logo(State(app): State<App>, Path(file): Path<String>, headers: HeaderMap) -> Result<Response> {
    let of_worker = app.clone();
    let find = move || {
        // A grid that cannot be read still has the logos named after their pack.
        let tiles = packs::tiles(&of_worker).unwrap_or_default();
        Ok::<_, Error>(pictures::logo(&of_worker.paths, &tiles, &file))
    };
    Ok(match app.workers.run("library", grid::LIMIT, find).await? {
        Some(logo) => static_files::send(logo, Cache::Ask, &headers).await,
        None => static_files::not_found(),
    })
}

async fn get_disks(State(app): State<App>) -> Json<Value> {
    Json(json!({"ok": true, "volumes": disks::describe_all(&app).await}))
}

/// Never a row number: a disk that comes while the page is open moves the rows.
#[derive(Deserialize)]
struct WhichDisk {
    device: String,
}

async fn post_mount(State(app): State<App>, JsonBody(body): JsonBody<WhichDisk>) -> Result<Json<Value>> {
    let detail = disks::mount(&app, body.device).await?;
    Ok(Json(json!({"ok": true, "detail": detail})))
}

async fn post_unmount(State(app): State<App>, JsonBody(body): JsonBody<WhichDisk>) -> Result<Json<Value>> {
    let detail = disks::eject(&app, body.device).await?;
    Ok(Json(json!({"ok": true, "detail": detail})))
}
