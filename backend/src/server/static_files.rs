//! Files, with what a browser may keep of them. Spec 01 §2.9.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    body::Body,
    http::{HeaderMap, HeaderValue, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;
use tower_http::services::ServeFile;

use crate::foundation::{errors, paths::existing_inside, text, worker::Workers};

/// A disk that sleeps takes some seconds to answer.
const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cache {
    /// Never kept: the page that names every other file.
    Never,
    /// Never kept, and never answered "unchanged": an edited theme is seen at the next load.
    NeverHeld,
    /// Kept, and asked about each time.
    Ask,
    /// Kept without asking: the name changes with the content.
    ForEver,
}

impl Cache {
    fn header(self) -> HeaderValue {
        HeaderValue::from_static(match self {
            Self::Never => "no-store",
            Self::NeverHeld => "no-store, must-revalidate",
            Self::Ask => "no-cache",
            Self::ForEver => "public, max-age=31536000, immutable",
        })
    }
}

/// Only `assets/<name>-<8 characters>.<ext>`: `covers/Pokemon - Sapphire.png` looks the same elsewhere.
pub fn cache_of_interface(file: &str) -> Cache {
    if ["index.html", "cover.html", "overlay.html"].contains(&file) {
        return Cache::Never;
    }
    let has_hash =
        file.strip_prefix("assets/").and_then(|name| name.rsplit_once('.')).is_some_and(|(name, ext)| {
            let hash =
                name.len().checked_sub(9).and_then(|at| name.get(at..)).and_then(|end| end.strip_prefix('-'));
            let is_hash =
                |hash: &str| hash.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
            !name.contains('/')
                && hash.is_some_and(is_hash)
                && !ext.is_empty()
                && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });
    if has_hash { Cache::ForEver } else { Cache::Ask }
}

/// From this table and not from the system: a PC that says `.js` is text leaves the TV blank.
fn content_type(path: &Path) -> &'static str {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match text::suffix(&name).to_lowercase().as_str() {
        ".js" | ".mjs" => "text/javascript; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".html" => "text/html; charset=utf-8",
        ".json" => "application/json",
        ".txt" => "text/plain; charset=utf-8",
        ".svg" => "image/svg+xml",
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".webp" => "image/webp",
        ".gif" => "image/gif",
        ".bmp" => "image/bmp",
        ".pdf" => "application/pdf",
        ".zip" => "application/zip",
        ".woff2" => "font/woff2",
        ".woff" => "font/woff",
        ".ttf" => "font/ttf",
        ".mp3" => "audio/mpeg",
        ".ogg" => "audio/ogg",
        ".wav" => "audio/wav",
        ".mp4" => "video/mp4",
        ".webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

pub fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({"detail": "Not Found"}))).into_response()
}

/// `folder/file`, or a 404 when that leaves the folder, links followed.
pub async fn send_inside(folder: &Path, file: &str, cache: Cache, headers: &HeaderMap) -> Response {
    let (folder, file) = (folder.to_owned(), file.to_owned());
    match look(move || existing_inside(&folder, &file)).await {
        Ok(Some(found)) => answer(found, cache, headers).await,
        Ok(None) => not_found(),
        Err(error) => error.into_response(),
    }
}

/// A file the feature has chosen itself.
pub async fn send(path: PathBuf, cache: Cache, headers: &HeaderMap) -> Response {
    match look(move || Some(path)).await {
        Ok(Some(found)) => answer(found, cache, headers).await,
        Ok(None) => not_found(),
        Err(error) => error.into_response(),
    }
}

struct Found {
    path: PathBuf,
    tag: String,
    date: String,
}

async fn look(find: impl FnOnce() -> Option<PathBuf> + Send + 'static) -> errors::Result<Option<Found>> {
    // Its own count of hung work: a slow disk of covers must not stop the pages of a feature.
    static WORKERS: std::sync::LazyLock<Workers> = std::sync::LazyLock::new(Workers::default);
    let look = move || {
        let Some(path) = find() else { return Ok(None) };
        let found = match path.metadata() {
            Ok(found) if found.is_file() => found,
            _ => return Ok(None),
        };
        let changed = found.modified().unwrap_or(UNIX_EPOCH);
        let nanos = changed.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let tag = format!("\"{nanos:x}-{:x}\"", found.len());
        Ok::<_, errors::Error>(Some(Found { path, tag, date: http_date(changed) }))
    };
    WORKERS.run("files", LIMIT, look).await
}

fn http_date(at: SystemTime) -> String {
    let at = jiff::Timestamp::try_from(at).unwrap_or_default();
    at.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

async fn answer(found: Found, cache: Cache, headers: &HeaderMap) -> Response {
    let mut response = if cache != Cache::NeverHeld && is_held(&found, headers) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        send_bytes(&found.path, headers).await
    };
    let answered = response.headers_mut();
    answered.insert(header::CACHE_CONTROL, cache.header());
    for (name, value) in [(header::ETAG, &found.tag), (header::LAST_MODIFIED, &found.date)] {
        if let Ok(value) = HeaderValue::from_str(value) {
            answered.insert(name, value);
        }
    }
    response
}

/// Whether the browser already has this very file. A date is only compared: ours is the one it gives back.
fn is_held(found: &Found, headers: &HeaderMap) -> bool {
    let text = |name| headers.get(name).and_then(|value: &HeaderValue| value.to_str().ok());
    match (text(header::IF_NONE_MATCH), text(header::IF_MODIFIED_SINCE)) {
        (Some(tags), _) => {
            let mut tags = tags.split(',').map(|tag| tag.trim().trim_start_matches("W/"));
            tags.any(|tag| tag == "*" || tag == found.tag)
        }
        (None, Some(date)) => date == found.date,
        (None, None) => false,
    }
}

/// The whole file, or the part a video asks for.
async fn send_bytes(path: &Path, headers: &HeaderMap) -> Response {
    let mut request = Request::new(Body::empty());
    if let Some(range) = headers.get(header::RANGE) {
        request.headers_mut().insert(header::RANGE, range.clone());
    }
    let Ok(kind) = content_type(path).parse() else { return not_found() };
    match ServeFile::new_with_mime(path, &kind).try_call(request).await {
        // Gone since it was looked at.
        Ok(sent) if sent.status() == StatusCode::NOT_FOUND => not_found(),
        Ok(sent) => sent.map(Body::new).into_response(),
        Err(error) => {
            log::warn!("{}: {error}", path.display());
            not_found()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 01 R41
    #[test]
    fn only_a_hashed_file_of_assets_is_kept_for_ever() {
        for (file, cache) in [
            ("index.html", Cache::Never),
            ("assets/index-B1xY_9-a.js", Cache::ForEver),
            ("assets/index.js", Cache::Ask),
            ("assets/logos/abc-12345678.png", Cache::Ask),
            ("Pokemon-Sapphire.png", Cache::Ask),
            ("assets/a-1234567.js", Cache::Ask),
            ("assets/é.js", Cache::Ask),
        ] {
            assert_eq!(cache_of_interface(file), cache, "{file}");
        }
    }

    // spec 01 R45
    #[test]
    fn types_come_from_the_table() {
        assert_eq!(content_type(Path::new("a/index.JS")), "text/javascript; charset=utf-8");
        assert_eq!(content_type(Path::new("a/clip.webm")), "video/webm");
        assert_eq!(content_type(Path::new("a/unknown")), "application/octet-stream");
    }

    #[test]
    fn dates_are_written_as_browsers_do() {
        let at = UNIX_EPOCH + Duration::from_secs(784_111_777);
        assert_eq!(http_date(at), "Sun, 06 Nov 1994 08:49:37 GMT");
    }
}
