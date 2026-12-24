//! The pages and what they ask. This program has every right on the PC, and any program or web site can talk
//! to a port of it: nothing is answered without the cookie, which the token of the address gives once.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, atomic::Ordering},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::oneshot, task::spawn_blocking};

use super::{Wizard, held, run::Answers};
use crate::secret::Secret;

const COOKIE: &str = "gamecore_setup";

struct Door {
    address: SocketAddr,
    /// Good once.
    token: Mutex<Option<String>>,
    cookie: String,
}

#[derive(Clone)]
struct Shared {
    wizard: Arc<Wizard>,
    door: Arc<Door>,
}

/// Shows the wizard and comes back when it is over.
pub fn serve(wizard: &Arc<Wizard>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let done = runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (token, cookie) = (random()?, random()?);
        let address = listener.local_addr()?;
        let door = Arc::new(Door { address, token: Mutex::new(Some(token.clone())), cookie });
        let pages = router(Shared { wizard: wizard.clone(), door });
        let (stop, stopped) = oneshot::channel::<()>();
        let served = tokio::spawn(async move {
            let stopped = async move {
                let _ = stopped.await;
            };
            axum::serve(listener, pages).with_graceful_shutdown(stopped).await
        });
        let opened = wizard.clone();
        let shown = format!("http://{address}/?token={token}");
        spawn_blocking(move || opened.system.open_wizard(&opened.shown, &shown))
            .await?
            .context("the installer's window")?;
        let ended = wizard.ended().await;
        // The answer to the page that left is still on its way.
        let _ = stop.send(());
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), served).await;
        ended
    });
    // A page may still wait for the network.
    runtime.shutdown_background();
    let started = wizard.start_what_was_stopped();
    done.and(started)
}

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("no random numbers: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn router(shared: Shared) -> Router {
    let file = |kind: &'static str, content: &'static [u8]| {
        get(move || async move { ([(header::CONTENT_TYPE, kind)], content) })
    };
    let script = "text/javascript; charset=utf-8";
    Router::new()
        .route("/", file("text/html; charset=utf-8", include_bytes!("page/index.html")))
        .route("/style.css", file("text/css; charset=utf-8", include_bytes!("page/style.css")))
        .route("/wizard.js", file(script, include_bytes!("page/wizard.js")))
        .route("/pages.js", file(script, include_bytes!("page/pages.js")))
        .route("/pad.js", file(script, include_bytes!("page/pad.js")))
        .route("/keyboard.js", file(script, include_bytes!("page/keyboard.js")))
        .route(
            "/font.woff2",
            file(
                "font/woff2",
                include_bytes!("../../../frontend/src/assets/fonts/source-sans-3/SourceSans3-var.woff2"),
            ),
        )
        .route("/logo.png", file("image/png", include_bytes!("../../../frontend/src/assets/logo.png")))
        .route("/api/pc", get(|State(shared): State<Shared>| ask(shared, Wizard::describe)))
        .route("/api/addons", get(|State(shared): State<Shared>| ask(shared, Wizard::addons)))
        .route("/api/folders", get(folders))
        .route("/api/check", post(check))
        .route("/api/logon-password", post(logon_password))
        .route("/api/defender", get(defender).post(open_defender))
        .route("/api/install", post(install))
        .route("/api/progress", get(progress))
        .route("/api/quit", post(quit))
        .route("/api/restart", post(restart))
        .layer(middleware::from_fn_with_state(shared.clone(), guard))
        .with_state(shared)
}

async fn guard(State(shared): State<Shared>, request: Request, next: Next) -> Response {
    let door = &shared.door;
    let headers = request.headers();
    let ours = format!("127.0.0.1:{}", door.address.port());
    // A web site whose name was made to lead here says its own name.
    let is_our_host = header_text(headers, header::HOST) == ours;
    let is_our_page =
        request.method() == Method::GET || header_text(headers, header::ORIGIN) == format!("http://{ours}");
    if !is_our_host || !is_our_page {
        return refused();
    }
    let given = request.uri().query().and_then(|query| query.strip_prefix("token="));
    if let Some(given) = given.filter(|_| request.uri().path() == "/") {
        let mut token = held(&door.token);
        if !token.as_deref().is_some_and(|token| is_same(token, given)) {
            return refused();
        }
        *token = None;
        let cookie = format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/", door.cookie);
        return ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response();
    }
    let cookies = header_text(headers, header::COOKIE);
    let cookie = cookies.split("; ").find_map(|pair| pair.strip_prefix(COOKIE)?.strip_prefix('='));
    if !cookie.is_some_and(|given| is_same(&door.cookie, given)) {
        return refused();
    }
    shared.wizard.seen();
    let mut answer = next.run(request).await;
    let headers = answer.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    );
    answer
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
}

fn is_same(ours: &str, given: &str) -> bool {
    ours.as_bytes().ct_eq(given.as_bytes()).into()
}

fn refused() -> Response {
    (StatusCode::FORBIDDEN, "Open the GameCore installer again.").into_response()
}

/// Off the async side: all of it reads the disk or runs a program.
async fn ask(shared: Shared, about: impl FnOnce(&Wizard) -> Value + Send + 'static) -> Response {
    match spawn_blocking(move || about(&shared.wizard)).await {
        Ok(answer) => Json(answer).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct Path {
    path: String,
}

async fn folders(State(shared): State<Shared>, Query(asked): Query<Path>) -> Response {
    ask(shared, move |wizard| wizard.folders(&asked.path)).await
}

async fn check(State(shared): State<Shared>, Json(answers): Json<Answers>) -> Response {
    ask(shared, move |wizard| match wizard.check(&answers) {
        Ok(_) => json!({}),
        Err(error) => json!({"problem": format!("{error:#}")}),
    })
    .await
}

#[derive(Deserialize)]
struct Password {
    player: String,
    password: String,
}

/// A wrong one would leave the PC at the sign-in screen, which a pad cannot pass.
async fn logon_password(State(shared): State<Shared>, Json(typed): Json<Password>) -> Response {
    ask(shared, move |wizard| {
        let answer = wizard.system.check_logon_password(&typed.player, &Secret::new(typed.password));
        json!({"answer": match answer {
            Some(true) => "good",
            Some(false) => "wrong",
            None => "unknown",
        }})
    })
    .await
}

async fn defender(State(shared): State<Shared>) -> Response {
    ask(shared, |wizard| json!({"lock": wizard.system.defender_lock()})).await
}

async fn open_defender(State(shared): State<Shared>) -> Response {
    ask(shared, |wizard| {
        let lock = wizard.system.defender_lock();
        let opened = lock.map_or(Ok(()), |page| wizard.system.open_defender(page));
        json!({"problem": opened.err().map(|error| format!("{error:#}"))})
    })
    .await
}

async fn install(State(shared): State<Shared>, Json(answers): Json<Answers>) -> Response {
    if shared.wizard.install(answers) {
        Json(json!({})).into_response()
    } else {
        StatusCode::CONFLICT.into_response()
    }
}

#[derive(Deserialize)]
struct Seen {
    seen: usize,
}

async fn progress(State(shared): State<Shared>, Query(asked): Query<Seen>) -> Response {
    Json(held(&shared.wizard.run).progress(asked.seen)).into_response()
}

#[derive(Deserialize)]
struct Leave {
    /// The player was told that an install runs, and leaves all the same.
    is_sure: bool,
}

async fn quit(State(shared): State<Shared>, Json(leave): Json<Leave>) -> Response {
    if held(&shared.wizard.run).is_running && !leave.is_sure {
        return StatusCode::CONFLICT.into_response();
    }
    shared.wizard.is_leaving.store(true, Ordering::SeqCst);
    Json(json!({})).into_response()
}

async fn restart(State(shared): State<Shared>) -> Response {
    if held(&shared.wizard.run).is_running {
        return StatusCode::CONFLICT.into_response();
    }
    ask(shared, |wizard| match wizard.system.restart_pc() {
        Ok(()) => {
            wizard.must_start.store(false, Ordering::SeqCst);
            wizard.is_leaving.store(true, Ordering::SeqCst);
            json!({})
        }
        Err(error) => json!({"problem": format!("{error:#}")}),
    })
    .await
}
