use std::{collections::HashSet, path::Path as FilePath};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{clips, covers, game::Game, kinds, manifest::Manifest, prefetch, scrape, texts};
use crate::{
    App,
    foundation::{Error, errors::Result, text, worker::Slow},
    server::{
        Path, Query,
        static_files::{Cache, send},
    },
};

const LOOK: std::time::Duration = std::time::Duration::from_secs(20);
const SEARCH: std::time::Duration = std::time::Duration::from_secs(600);

/// `{*rest}` is a game, or a game followed by `/media/<type>`: a wildcard can only end a path.
pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/covers/{system_id}/{*filename}", get(cover))
        .route("/api/media/{system_id}/{*rest}", get(media))
        .route("/api/metadata/{system_id}/{*filename}", get(metadata))
        .route("/api/standby/videos", get(standby))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    refresh: Option<String>,
}

impl Asked {
    fn is_refresh(&self) -> Result<bool> {
        match self.refresh.as_deref().map(str::to_lowercase).as_deref() {
            None | Some("0" | "false" | "no" | "off" | "f" | "n") => Ok(false),
            Some("1" | "true" | "yes" | "on" | "t" | "y") => Ok(true),
            Some(_) => Err(Error::invalid("refresh is true or false")),
        }
    }
}

async fn find(app: &App, system: String, filename: String) -> Result<Game> {
    let app_ = app.clone();
    app.workers.run("library", LOOK, move || Game::find(&app_, &system, &filename)).await
}

/// Waits for the search, which may take minutes: the grid shows a picture when there is one.
async fn cover(
    State(app): State<App>,
    Path((system, filename)): Path<(String, String)>,
    Query(asked): Query<Asked>,
    headers: HeaderMap,
) -> Result<Response> {
    let is_refresh = asked.is_refresh()?;
    let game = find(&app, system, filename).await?;
    let cover = covers::cover(&app, game, is_refresh).await?;
    let cover = cover.ok_or_else(|| Error::not_found("Cover not found"))?;
    Ok(send(cover, Cache::Ask, &headers).await)
}

async fn media(
    State(app): State<App>,
    Path((system, rest)): Path<(String, String)>,
    Query(asked): Query<Asked>,
    headers: HeaderMap,
) -> Result<Response> {
    let is_refresh = asked.is_refresh()?;
    if let Some((filename, slug)) = rest.rsplit_once("/media/")
        && !slug.contains('/')
    {
        let game = find(&app, system, filename.to_owned()).await?;
        return one_media(&app, game, slug, &headers).await;
    }
    let game = find(&app, system, rest).await?;
    let manifest = manifest(&app, &game, is_refresh).await?;
    Ok(Json(listed(manifest)).into_response())
}

fn listed(manifest: Option<Manifest>) -> Value {
    let Some(manifest) = manifest else {
        return json!({"found": false, "available": false, "media": {}, "meta": {},
            "notes": ["no media source configured"]});
    };
    if !manifest.found {
        return json!({"found": false, "available": true, "media": {}, "meta": {},
            "unreachable": manifest.unreachable, "notes": manifest.notes});
    }
    // Never the address: a page would use up the quota of the console.
    let real = manifest.media.iter().filter(|(_, medium)| !medium.blank);
    let media: Map<String, Value> = real
        .map(|(slug, medium)| {
            let shown = json!({"category": medium.category, "kind": medium.kind, "region": medium.region,
                "cached": medium.file.is_some()});
            (slug.clone(), shown)
        })
        .collect();
    json!({"found": true, "available": true, "source": manifest.source, "matched_by": manifest.matched_by,
        "meta": texts::from_manifest(&manifest), "media": media})
}

/// One found is given as it is on the disk; only a missing or a refused one is looked for.
async fn manifest(app: &App, game: &Game, is_refresh: bool) -> Result<Option<Manifest>> {
    let lock = app.media.lock(game).await;
    if !is_refresh {
        let folder = (app.clone(), game.clone());
        let read = move || Ok::<_, Error>(Manifest::read(&folder.1.known_folder(&folder.0.paths)));
        let known = app.workers.run("covers", LOOK, read).await?;
        if let Some(known) = known.filter(|known| known.found) {
            return Ok(Some(known));
        }
    }
    let (app_, game) = (app.clone(), game.clone());
    let search = move || {
        let _lock = lock;
        Ok::<_, Error>(scrape::manifest(&app_, &game, is_refresh))
    };
    app.workers.run_slow(Slow::Downloads, SEARCH, search).await
}

async fn one_media(app: &App, game: Game, slug: &str, headers: &HeaderMap) -> Result<Response> {
    let manifest = manifest(app, &game, false).await?;
    let manifest = manifest.ok_or_else(|| Error::not_found("No media source configured"))?;
    if !manifest.found {
        return Err(Error::not_found("Game not found by any source"));
    }
    if !manifest.media.contains_key(slug) {
        // Two levels, as the themes read it.
        let detail = json!({"detail": format!("No media of type '{slug}' for this game"),
            "available": manifest.media.keys().collect::<Vec<_>>()});
        return Ok((StatusCode::NOT_FOUND, Json(json!({"detail": detail}))).into_response());
    }
    let path = if kinds::is_slug(slug) { prefetch::fetch(app, &game, slug).await? } else { None };
    let refused = || Error::refused(StatusCode::BAD_GATEWAY, format!("Could not fetch '{slug}'"));
    let path = path.ok_or_else(refused)?;
    let kind = other_content_type(&path);
    let mut answer = send(path, Cache::Ask, headers).await;
    if let Some(kind) = kind.filter(|_| answer.headers().contains_key(header::CONTENT_TYPE)) {
        answer.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    }
    Ok(answer)
}

/// Those only a scraper gives, which the table of `static_files` does not have.
fn other_content_type(path: &FilePath) -> Option<&'static str> {
    match text::suffix(&path.file_name()?.to_string_lossy()) {
        ".pdf" => Some("application/pdf"),
        ".bmp" => Some("image/bmp"),
        ".zip" => Some("application/zip"),
        _ => None,
    }
}

async fn metadata(
    State(app): State<App>,
    Path((system, filename)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let game = find(&app, system, filename).await?;
    texts::text(&app, game).await?.map(Json).ok_or_else(|| Error::not_found("No metadata"))
}

/// `?favourite=<system>:<game>`, as often as there are favourites: they are kept by the theme.
async fn standby(
    State(app): State<App>,
    Query(asked): Query<Vec<(String, String)>>,
) -> Result<Json<clips::Playlist>> {
    let favourites: HashSet<(String, String)> = asked
        .iter()
        .filter(|(name, _)| name == "favourite")
        .filter_map(|(_, favourite)| favourite.split_once(':'))
        .map(|(system, game)| (system.to_lowercase(), game.to_owned()))
        .collect();
    clips::playlist(&app, favourites).await.map(Json)
}

#[cfg(test)]
mod tests;
