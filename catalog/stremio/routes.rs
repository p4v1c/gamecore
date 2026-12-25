//! The relay in front of `web.stremio.com`. It lives as long as Stremio, on this PC only.

use std::{io, process::ExitStatus, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use tokio::{net::TcpListener, runtime};
use ureq::Agent;

const ORIGIN: &str = "https://web.stremio.com";
/// Fixed: the account is stored under the address of the page, port included.
const HOST: &str = "127.0.0.1:8098";
/// Stremio on Windows puts a box, that no pad can close, over a page that has not said this within 30 s. Said
/// for it, since the relay tries again by itself.
const READY: &str =
    r#"<script>window.chrome?.webview?.postMessage('{"id":1,"args":["app-ready"]}')</script>"#;
/// A service worker would keep pages of before this script, and answer for a relay that is gone.
const NO_WORKER: &str = "<script>if (navigator.serviceWorker) { \
    navigator.serviceWorker.getRegistrations().then((all) => all.forEach((one) => one.unregister())).catch(() => {}); \
    navigator.serviceWorker.register = () => new Promise(() => {}) }</script>";
const SCRIPTS: [(&str, &str); 2] = [
    ("/__gc/keyboard.js", include_str!("../../electron/browser/keyboard.js")),
    ("/__gc/pad.js", include_str!("pad.js")),
];
/// What YouTube and Twitch show too without a network.
const UNREACHABLE: &str = r#"<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="3">
<body style="background:#000;color:#ccc;font:48px sans-serif;height:90vh;display:grid;place-items:center">
Stremio cannot be reached. Trying again…</body>"#;
const PAGE_LIMIT: Duration = Duration::from_secs(5);
const FILE_LIMIT: Duration = Duration::from_secs(30);
const LARGEST: u64 = 64 << 20;
const UP: [HeaderName; 6] = [
    header::ACCEPT,
    header::ACCEPT_LANGUAGE,
    header::IF_NONE_MATCH,
    header::IF_MODIFIED_SINCE,
    header::RANGE,
    header::USER_AGENT,
];
const DOWN: [HeaderName; 6] = [
    header::CONTENT_TYPE,
    header::ETAG,
    header::LAST_MODIFIED,
    header::CACHE_CONTROL,
    header::CONTENT_RANGE,
    header::ACCEPT_RANGES,
];

pub fn address() -> String {
    format!("http://{HOST}/")
}

/// Runs `work`, with the relay beside it. An error also when another program has its port.
pub fn while_relayed(
    work: impl FnOnce() -> io::Result<ExitStatus> + Send + 'static,
) -> io::Result<ExitStatus> {
    let runtime = runtime::Builder::new_multi_thread().enable_all().build()?;
    let answer = runtime.block_on(async {
        let listener = TcpListener::bind(HOST).await?;
        tokio::spawn(async move { axum::serve(listener, relay(ORIGIN)).await });
        tokio::task::spawn_blocking(work).await?
    });
    // A page still being fetched is of no use to anybody.
    runtime.shutdown_background();
    answer
}

struct Relay {
    origin: String,
    agent: Agent,
}

fn relay(origin: &str) -> Router {
    let agent = Agent::config_builder().http_status_as_error(false).build().into();
    Router::new().fallback(answer).with_state(Arc::new(Relay { origin: origin.into(), agent }))
}

async fn answer(State(relay): State<Arc<Relay>>, request: Request) -> Response {
    let headers = request.headers();
    // Another site cannot reach this through a name that leads here.
    if headers.get(header::HOST).is_none_or(|host| host != HOST) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let uri = request.uri();
    if let Some((_, script)) = SCRIPTS.iter().find(|(path, _)| *path == uri.path()) {
        let headers =
            [(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")];
        return (headers, *script).into_response();
    }
    let is_page = headers.get(header::ACCEPT).is_some_and(|kinds| text_of(kinds).contains("text/html"));
    let path = uri.path_and_query().map(ToString::to_string).unwrap_or_default();
    let asked = headers.clone();
    let got = tokio::task::spawn_blocking(move || relay.fetch(&path, &asked, is_page)).await;
    let (status, headers, body) = match got {
        Ok(Ok(got)) => got,
        _ => (StatusCode::BAD_GATEWAY, HeaderMap::new(), Vec::new()),
    };
    // Not an error: Stremio would show its box.
    if is_page && status.is_server_error() {
        let headers = [(header::CONTENT_TYPE, "text/html"), (header::CACHE_CONTROL, "no-store")];
        return (headers, format!("{UNREACHABLE}{READY}")).into_response();
    }
    let is_html =
        headers.get(header::CONTENT_TYPE).is_some_and(|kind| text_of(kind).starts_with("text/html"));
    let body = if is_html { with_scripts(body) } else { body };
    let mut answer = (status, Body::from(body)).into_response();
    // Not its rules on scripts: they would refuse ours.
    copy(&headers, answer.headers_mut(), &DOWN);
    answer
}

fn text_of(value: &header::HeaderValue) -> &str {
    value.to_str().unwrap_or_default()
}

fn copy(from: &HeaderMap, to: &mut HeaderMap, names: &[HeaderName]) {
    for name in names {
        if let Some(value) = from.get(name) {
            to.insert(name, value.clone());
        }
    }
}

type Got = (StatusCode, HeaderMap, Vec<u8>);

impl Relay {
    fn fetch(&self, path: &str, asked: &HeaderMap, is_page: bool) -> Result<Got, ureq::Error> {
        let limit = if is_page { PAGE_LIMIT } else { FILE_LIMIT };
        let mut up = self.agent.get(format!("{}{path}", self.origin));
        if let Some(headers) = up.headers_mut() {
            copy(asked, headers, &UP);
        }
        let mut got = up.config().timeout_global(Some(limit)).build().call()?;
        let body = got.body_mut().with_config().limit(LARGEST).read_to_vec()?;
        Ok((got.status(), got.headers().clone(), body))
    }
}

/// Ours come first in the page, before anything of Stremio runs.
fn with_scripts(page: Vec<u8>) -> Vec<u8> {
    let Some(at) = page.windows(6).position(|tag| tag.eq_ignore_ascii_case(b"<head>")) else { return page };
    let (start, end) = page.split_at(at + 6);
    let tags: String = SCRIPTS.iter().map(|(path, _)| format!(r#"<script src="{path}"></script>"#)).collect();
    [start, READY.as_bytes(), NO_WORKER.as_bytes(), tags.as_bytes(), end].concat()
}

#[cfg(test)]
mod tests {
    use axum::{body::to_bytes, routing::get};
    use tower::ServiceExt;

    use super::*;

    async fn ask(origin: &str, path: &str, headers: &[(&str, &str)]) -> (u16, HeaderMap, String) {
        let mut request = Request::builder().uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let answer = relay(origin).oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        let (parts, body) = answer.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        (parts.status.as_u16(), parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn stremio() -> String {
        let page = || async {
            let rules = [
                ("content-type", "text/html"),
                ("content-security-policy", "script-src 'none'"),
                ("etag", "7"),
            ];
            (rules, "<!doctype html><HEAD><title>S</title></HEAD>")
        };
        let echo = |headers: HeaderMap| async move {
            format!("{:?} {:?}", headers.get("range"), headers.get("cookie"))
        };
        let site = Router::new()
            .route("/", get(page))
            .route("/film", get(echo))
            .route("/down", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, site).await });
        address
    }

    #[tokio::test]
    async fn the_page_gets_the_keyboard_before_its_own_scripts() {
        let site = stremio().await;
        let (status, headers, page) = ask(&site, "/", &[("host", HOST), ("accept", "text/html")]).await;
        assert_eq!((status, headers.get("etag").unwrap().to_str().unwrap()), (200, "7"));
        assert!(headers.get("content-security-policy").is_none());
        let place = |text: &str| page.find(text).unwrap_or_else(|| panic!("no {text} in {page}"));
        assert!(place("app-ready") < place("/__gc/keyboard.js"));
        assert!(
            place("/__gc/keyboard.js") < place("/__gc/pad.js") && place("/__gc/pad.js") < place("<title>")
        );
        let (_, _, script) = ask(&site, "/__gc/pad.js", &[("host", HOST)]).await;
        assert!(script.contains("pad-keyboard"));
        let (_, _, echo) =
            ask(&site, "/film", &[("host", HOST), ("range", "bytes=0-1"), ("cookie", "a")]).await;
        assert_eq!(echo, r#"Some("bytes=0-1") None"#);
    }

    #[tokio::test]
    async fn another_site_cannot_use_the_relay() {
        let site = stremio().await;
        assert_eq!(ask(&site, "/", &[("host", "evil.example:8098")]).await.0, 403);
        assert_eq!(ask(&site, "/__gc/pad.js", &[]).await.0, 403);
    }

    #[tokio::test]
    async fn without_a_network_the_page_tries_again() {
        let (site, nobody) = (stremio().await, "http://127.0.0.1:1");
        for (origin, path) in [(site.as_str(), "/down"), (nobody, "/")] {
            let (status, headers, page) = ask(origin, path, &[("host", HOST), ("accept", "text/html")]).await;
            assert_eq!((status, headers.get("cache-control").unwrap().to_str().unwrap()), (200, "no-store"));
            assert!(page.contains("Trying again") && page.contains("app-ready"));
        }
        assert_eq!(ask(nobody, "/a.js", &[("host", HOST)]).await.0, 502);
    }
}
