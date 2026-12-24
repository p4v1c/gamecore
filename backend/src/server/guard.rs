//! Refuses what a web page of somebody else asks. Spec 01 §2.2, §4.1.
//!
//! This server has no password on the PC itself, and the PC runs browsers. Without this, an advertisement
//! could end the game by sending a form to `/api/games/kill`.

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::App;

const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

pub async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if is_allowed(request.method(), headers, app.config.port) {
        return next.run(request).await;
    }
    (StatusCode::FORBIDDEN, Json(json!({"detail": "cross-origin request refused"}))).into_response()
}

/// `port`: this server's own. Also asked before a websocket is accepted.
pub fn is_allowed(method: &Method, headers: &HeaderMap, port: u16) -> bool {
    if !is_host_ours(headers, port) {
        return false;
    }
    let is_socket = text(headers, "upgrade").eq_ignore_ascii_case("websocket");
    let only_reads = [Method::GET, Method::HEAD, Method::OPTIONS].contains(method);
    // A page of another site cannot see the answer to a read, but can hear a socket.
    (only_reads && !is_socket) || is_origin_ours(headers, port)
}

/// A header that is not plain text is one no browser sends: it matches nothing.
fn text<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers.get(name).map_or("", |value| value.to_str().unwrap_or("?"))
}

/// `false`: a page whose name was pointed at this PC, and which would then be its own origin here. Clients
/// of the home network come with Caddy's port.
fn is_host_ours(headers: &HeaderMap, port: u16) -> bool {
    let (host, asked) = split(text(headers, "host"), 80);
    asked != port || LOOPBACK.contains(&host.as_str())
}

fn is_origin_ours(headers: &HeaderMap, port: u16) -> bool {
    if text(headers, "sec-fetch-site") == "cross-site" {
        return false;
    }
    if !headers.contains_key(header::ORIGIN) || text(headers, "origin").is_empty() {
        // A script or an addon. A browser always says where a write to another site comes from.
        return true;
    }
    let Some((scheme, rest)) = text(headers, "origin").split_once("://").filter(|(_, rest)| !rest.is_empty())
    else {
        return false;
    };
    let origin = split(rest, if scheme == "https" { 443 } else { 80 });
    let host = split(text(headers, "host"), origin.1);
    // This is how the home network signs in, from whatever address it used: never a list of names.
    if origin == host {
        return true;
    }
    let are_here = LOOPBACK.contains(&origin.0.as_str()) && LOOPBACK.contains(&host.0.as_str());
    are_here && (origin.1 == host.1 || origin.1 == port)
}

/// `[::1]:8765` is `("::1", 8765)`.
fn split(address: &str, default: u16) -> (String, u16) {
    let address = address.trim().to_lowercase();
    let (host, port) = match address.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once(']').unwrap_or((rest, ""));
            (host, port.trim_start_matches(':'))
        }
        None => address.split_once(':').unwrap_or((&address, "")),
    };
    (host.to_owned(), port.parse().unwrap_or(default))
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderName, HeaderValue};

    use super::*;

    const PORT: u16 = 8765;

    fn asks(method: Method, headers: &[(&str, &str)]) -> bool {
        let headers = headers
            .iter()
            .map(|(name, value)| (name.parse::<HeaderName>().unwrap(), HeaderValue::from_str(value).unwrap()))
            .collect();
        is_allowed(&method, &headers, PORT)
    }

    fn post(host: &str, origin: &str) -> bool {
        asks(Method::POST, &[("host", host), ("origin", origin)])
    }

    // spec 01 R1
    #[test]
    fn a_request_without_an_origin_is_accepted() {
        assert!(asks(Method::POST, &[("host", "127.0.0.1:8765")]));
        assert!(asks(Method::GET, &[("host", "localhost:8765"), ("upgrade", "websocket")]));
    }

    // spec 01 R2
    #[test]
    fn every_name_of_this_pc_is_the_same_place() {
        for host in ["localhost:8765", "127.0.0.1:8765", "[::1]:8765"] {
            for origin in ["http://localhost:8765", "http://127.0.0.1:8765", "http://[::1]:8765"] {
                assert!(post(host, origin), "{origin} to {host}");
            }
        }
    }

    // spec 01 R3
    #[test]
    fn a_client_of_the_home_network_is_known_by_its_own_host() {
        assert!(post("192.168.1.20:8443", "https://192.168.1.20:8443"));
        assert!(post("gamecore.local", "https://gamecore.local"));
        assert!(!post("192.168.1.20:8443", "https://192.168.1.21:8443"));
    }

    // spec 01 R4, R5
    #[test]
    fn everybody_else_is_refused() {
        for origin in [
            "https://evil.example",
            "http://localhost:3000",
            "http://localhost.evil.example:8765",
            "null",
            "http://",
            "8765",
        ] {
            assert!(!post("127.0.0.1:8765", origin), "{origin}");
        }
        let cross = [("host", "127.0.0.1:8765"), ("sec-fetch-site", "cross-site")];
        assert!(!asks(Method::POST, &cross));
    }

    // spec 01 R6
    #[test]
    fn a_read_from_another_site_is_answered_and_a_socket_is_not() {
        let from = ("origin", "https://evil.example");
        assert!(asks(Method::GET, &[("host", "127.0.0.1:8765"), from]));
        assert!(!asks(Method::GET, &[("host", "127.0.0.1:8765"), from, ("upgrade", "websocket")]));
    }

    // spec 01 R7
    #[test]
    fn a_foreign_name_pointed_at_this_pc_is_refused_even_for_a_read() {
        let host = ("host", "evil.example:8765");
        assert!(!asks(Method::GET, &[host]));
        assert!(!asks(Method::POST, &[host, ("origin", "http://evil.example:8765")]));
        assert!(!asks(Method::GET, &[host, ("upgrade", "websocket")]));
    }
}
