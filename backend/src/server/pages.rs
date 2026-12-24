//! The interface, its two small windows, and the folders of pictures and themes. Spec 01 §2.9.

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header::ALLOW},
    response::{IntoResponse, Response},
    routing::get,
};
use percent_encoding::percent_decode_str;
use serde_json::json;

use super::{
    Path,
    static_files::{self, Cache},
};
use crate::App;

pub fn routes() -> Router<App> {
    Router::new()
        // Two windows of the shell, with small pages of their own.
        .route("/cover", get(cover_page))
        .route("/overlay", get(overlay_page))
        .route("/covers/{*file}", get(cover))
        .route("/assets/overlays/{*file}", get(overlay))
        .route("/themes/{*file}", get(theme))
}

async fn cover_page(State(app): State<App>, headers: HeaderMap) -> Response {
    static_files::send_inside(&app.paths.interface(), "cover.html", Cache::Never, &headers).await
}

async fn overlay_page(State(app): State<App>, headers: HeaderMap) -> Response {
    static_files::send_inside(&app.paths.interface(), "overlay.html", Cache::Never, &headers).await
}

async fn cover(State(app): State<App>, Path(file): Path<String>, headers: HeaderMap) -> Response {
    static_files::send_inside(&app.paths.covers(), &file, Cache::Ask, &headers).await
}

async fn overlay(State(app): State<App>, Path(file): Path<String>, headers: HeaderMap) -> Response {
    static_files::send_inside(&app.paths.overlays(), &file, Cache::Ask, &headers).await
}

async fn theme(State(app): State<App>, Path(file): Path<String>, headers: HeaderMap) -> Response {
    static_files::send_inside(&app.paths.themes(), &file, Cache::NeverHeld, &headers).await
}

/// Whatever no route knows: a file of the interface, or nothing. Also a known address with another method.
pub async fn fallback(State(app): State<App>, request: Request) -> Response {
    if ![Method::GET, Method::HEAD].contains(request.method()) {
        let detail = json!({"detail": "Method Not Allowed"});
        return (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, "GET, HEAD")], Json(detail)).into_response();
    }
    let path = request.uri().path().trim_start_matches('/');
    let Ok(file) = percent_decode_str(path).decode_utf8() else {
        return static_files::not_found();
    };
    let file = if file.is_empty() { "index.html" } else { &file };
    let cache = static_files::cache_of_interface(file);
    static_files::send_inside(&app.paths.interface(), file, cache, request.headers()).await
}
