use std::time::Duration;

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    credentials::SESSION_SECONDS,
    own_names::is_own_name,
    sign_in::{Answer, sign_in},
};
use crate::{
    App,
    foundation::{Error, errors::Result},
    server::Query,
};

const COOKIE: &str = "gc_session";
/// Passwords, never more: a phone without one could otherwise fill the memory of the PC.
const LONGEST_BODY: usize = 16 * 1024;
/// Two small files.
const LIMIT: Duration = Duration::from_secs(5);
/// What Python's `quote` leaves as it is.
const ENCODED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

pub fn routes() -> Router<App> {
    Router::new()
        .route("/login", get(get_page))
        .route("/api/auth/tls-ask", get(get_certificate))
        .route("/api/auth/verify", get(get_session))
        .route("/api/auth/change-password", post(post_password))
        .route("/api/auth/login", post(post_login))
        .route("/api/auth/logout", post(post_logout))
}

/// Holds all it needs: nothing else is served before the password.
async fn get_page() -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Html(include_str!("login.html"))).into_response()
}

#[derive(Deserialize)]
struct Certificate {
    #[serde(default)]
    domain: String,
}

async fn get_certificate(State(app): State<App>, Query(asked): Query<Certificate>) -> Result<StatusCode> {
    let is_own = is_own_name(&app, &asked.domain).await?;
    Ok(if is_own { StatusCode::OK } else { StatusCode::FORBIDDEN })
}

/// Asked by Caddy for every request of the home network. Anything but a 2xx is what the phone gets.
async fn get_session(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    let cookies: Vec<String> = cookies(&headers).map(str::to_owned).collect();
    let of_worker = app.clone();
    let is_good = move || {
        let is_good = |cookie: &String| of_worker.auth.credentials.is_cookie_good(cookie);
        Ok::<_, Error>(cookies.iter().any(is_good))
    };
    if app.workers.run("auth", LIMIT, is_good).await? {
        return Ok((StatusCode::NO_CONTENT, [("x-gc-user", "gamecore")]).into_response());
    }
    if !text(&headers, "accept").contains("text/html") {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    let next = utf8_percent_encode(page_of_this_host(text(&headers, "x-forwarded-uri")), ENCODED);
    Ok((StatusCode::FOUND, [(header::LOCATION, format!("/login?next={next}"))]).into_response())
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
}

fn cookies(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    let pairs = headers.get_all(header::COOKIE).into_iter().filter_map(|line| line.to_str().ok());
    pairs.flat_map(|line| line.split(';')).filter_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim() == COOKIE).then_some(value.trim())
    })
}

/// Where to go after the password. A browser takes `//evil`, `/\evil` and `/<tab>/evil` for another host.
fn page_of_this_host(asked: &str) -> &str {
    let is_path = asked.strip_prefix('/').is_some_and(|rest| !rest.starts_with(['/', '\\']));
    if is_path && !asked.contains(|letter: char| letter.is_ascii_control()) { asked } else { "/" }
}

async fn post_login(State(app): State<App>, request: Request) -> Result<Response> {
    let address = address(request.headers());
    let body = read(request.into_body()).await?;
    Ok(answer(sign_in(&app, address, field(&body, "password"), None).await?))
}

/// Caddy refuses this address to the home network: only a program of this PC reaches it.
async fn post_password(State(app): State<App>, request: Request) -> Result<Response> {
    let address = address(request.headers());
    let body = read(request.into_body()).await?;
    let new = field(&body, "new");
    if new.is_empty() {
        return Ok(refusal(StatusCode::BAD_REQUEST, "empty_password"));
    }
    Ok(answer(sign_in(&app, address, field(&body, "current"), Some(new)).await?))
}

async fn post_logout() -> Response {
    let gone =
        format!("{COOKIE}=\"\"; expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; Path=/; SameSite=lax");
    ([(header::SET_COOKIE, gone)], Json(json!({"ok": true}))).into_response()
}

fn answer(answer: Answer) -> Response {
    match answer {
        Answer::NotSet => refusal(StatusCode::SERVICE_UNAVAILABLE, "auth_not_configured"),
        Answer::Wrong => refusal(StatusCode::UNAUTHORIZED, "bad_password"),
        Answer::TooMany(seconds) => {
            let body = json!({"ok": false, "error": "too_many_attempts", "retry_in": seconds});
            let wait = [(header::RETRY_AFTER, seconds.to_string())];
            (StatusCode::TOO_MANY_REQUESTS, wait, Json(body)).into_response()
        }
        Answer::Right { cookie } => {
            let cookie = format!(
                "{COOKIE}={cookie}; HttpOnly; Max-Age={SESSION_SECONDS}; Path=/; SameSite=lax; Secure"
            );
            ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
        }
    }
}

/// The sign-in page chooses its sentence by this word.
fn refusal(status: StatusCode, word: &str) -> Response {
    (status, Json(json!({"ok": false, "error": word}))).into_response()
}

/// This server is heard on this PC only, so whoever comes from the home network is named by Caddy.
fn address(headers: &HeaderMap) -> String {
    match text(headers, "x-forwarded-for").split(',').next().map(str::trim) {
        Some(address) if !address.is_empty() => address.to_owned(),
        _ => "this PC".to_owned(),
    }
}

/// What is not JSON is an empty body, as it always was. The rest of one that is too long is not read.
async fn read(body: Body) -> Result<Value> {
    let bytes = to_bytes(body, LONGEST_BODY)
        .await
        .map_err(|_| Error::refused(StatusCode::PAYLOAD_TOO_LARGE, "Request too large"))?;
    Ok(serde_json::from_slice(&bytes).unwrap_or_default())
}

fn field(body: &Value, name: &str) -> String {
    match body.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}
