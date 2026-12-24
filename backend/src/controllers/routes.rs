//! `/api/controllers/*`, and the socket of the mapping wizard. A refusal is a 200 with `ok: false` and a
//! sentence, as the interface reads it. Spec 06 §2.

use std::{collections::BTreeMap, time::Duration};

use axum::{
    Json, Router,
    extract::{
        State,
        ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade, close_code},
    },
    response::Response,
    routing::{any, get, post},
};
use platform::PadEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::broadcast::error::RecvError, time::timeout};

use super::{
    capture::{self, Capture, ENDED, Presses, STEPS, Session},
    mapping_line::MappingLine,
    profiling, screen, sdl_answers,
};
use crate::{
    App,
    foundation::{Error, PackId, errors::Result, worker::Deadline},
    packs::{self, UsbClass},
    server::JsonBody,
};

const FAMILY: &str = "the controllers";
/// The catalogue, the switch, the owner's mappings.
const FILES: Duration = Duration::from_secs(10);
/// Every emulator is written.
const SWITCH: Duration = Duration::from_secs(20);
/// Both SDL are asked once.
const SDL: Duration = Duration::from_secs(2 * sdl_answers::ASK.as_secs() + 4);
/// SDL needs a second to find what is there, more on a slow PC.
const FIRST_LOOK: Duration = Duration::from_secs(3);
/// A page that takes nothing for this long is closed.
const SEND: Duration = Duration::from_secs(2);
/// The page has nothing to say here.
const LONGEST_MESSAGE: usize = 64 * 1024;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/controllers/autoconfig", get(read_switch).post(set_switch))
        .route("/api/controllers/devices", get(list_devices))
        .route("/api/controllers/pads", get(list_pads))
        .route("/api/controllers/mapping/saved", get(list_saved))
        .route("/api/controllers/mapping/start", post(start))
        .route("/api/controllers/mapping/commit", post(commit))
        .route("/api/controllers/mapping/cancel", post(cancel))
        .route("/api/controllers/mapping/forget", post(forget))
        .route("/api/ws/controllers/mapping", any(listen))
}

fn refusal(sentence: &str) -> Json<Value> {
    Json(json!({"ok": false, "error": sentence}))
}

/// The switch, and where each emulator stands. `effective`: with the console's switch off every emulator is
/// off, whatever its own says. `releasable`: turning it off empties something.
fn switch_view(app: &App) -> Result<Value> {
    let switch = app.controllers.autoconfig.read();
    let row = |chosen: profiling::PadPack| {
        let own = chosen.is_on(&switch);
        json!({"id": chosen.pack.id, "label": chosen.pack.label, "enabled": own,
            "effective": switch.is_on() && own, "releasable": chosen.can_release()})
    };
    let packs: Vec<Value> = profiling::pad_packs(app)?.into_iter().map(row).collect();
    Ok(json!({"ok": true, "enabled": switch.is_on(), "packs": packs}))
}

async fn read_switch(State(app): State<App>) -> Result<Json<Value>> {
    let of_work = app.clone();
    app.workers.run(FAMILY, FILES, move || switch_view(&of_work)).await.map(Json)
}

#[derive(Deserialize)]
struct SwitchBody {
    enabled: bool,
    /// Absent: the switch of the console.
    pack: Option<String>,
}

#[derive(Serialize)]
struct SwitchAnswer {
    #[serde(flatten)]
    view: Value,
    released: Vec<String>,
    reprofiling: bool,
}

async fn set_switch(State(app): State<App>, JsonBody(body): JsonBody<SwitchBody>) -> Result<Json<Value>> {
    let SwitchBody { enabled, pack } = body;
    let unknown = |name: &str| refusal(&format!("no such emulator: {name}"));
    let id = match &pack {
        None => None,
        Some(name) => match PackId::parse(name) {
            Some(id) => Some(id),
            None => return Ok(unknown(name)),
        },
    };
    let deadline = Deadline::after(SWITCH);
    let (of_work, of_deadline) = (app.clone(), deadline.clone());
    let done = app.workers.run(FAMILY, SWITCH, move || {
        let released = match profiling::switch(&of_work, id.as_ref(), enabled, &of_deadline) {
            // Before anything was written.
            Err(Error::Refused { status, .. }) if status == axum::http::StatusCode::BAD_REQUEST => {
                return Ok(None);
            }
            released => released?,
        };
        switch_view(&of_work).map(|view| Some((released, view)))
    });
    let done = done.await;
    deadline.close();
    if done.is_err() && !enabled {
        // The switch may still be on, with the pads out of some emulators already.
        super::request_reprofile(&app);
    }
    let Some((released, view)) = done? else { return Ok(unknown(&pack.unwrap_or_default())) };
    if enabled {
        super::request_reprofile(&app);
    }
    Ok(Json(json!(SwitchAnswer { view, released, reprofiling: enabled })))
}

/// The accessories the packs know that are no pads, and whether each is plugged in. Read only.
async fn list_devices(State(app): State<App>) -> Json<Value> {
    let of_work = app.clone();
    let rows = app.workers.run(FAMILY, FILES, move || device_rows(&of_work)).await;
    let rows = rows.unwrap_or_else(|error| {
        log::warn!("the accessories are not listed: {}", error.words());
        Vec::new()
    });
    Json(json!({"ok": true, "devices": rows}))
}

fn device_rows(app: &App) -> Result<Vec<Value>> {
    let packs = packs::every_pack(app)?;
    let present = app.machine.usb.inventory()?;
    let rows = packs.iter().flat_map(|listed| {
        listed.pack.usb.iter().map(|usb| {
            let id = usb.vid_pid.to_lowercase();
            let found = present.get(&id);
            let class = match usb.class {
                UsbClass::Gamepad => "gamepad",
                UsbClass::Adapter => "adapter",
                UsbClass::Wheel => "wheel",
                UsbClass::Lightgun => "lightgun",
                UsbClass::Arcade => "arcade",
            };
            let label = usb.label.as_deref().unwrap_or(&usb.vid_pid);
            json!({"system_id": listed.pack.id, "system_label": listed.pack.label, "vid_pid": id,
                "class": class, "label": label, "note": usb.note, "detected_as": found.map_or("", String::as_str),
                "status": if found.is_some() { "present" } else { "absent" }})
        })
    });
    Ok(rows.collect())
}

async fn list_pads(State(app): State<App>) -> Result<Json<Value>> {
    // A page opened as the console starts would read that nothing is connected.
    let _ = timeout(FIRST_LOOK, app.controllers.first_look.cancelled()).await;
    let of_work = app.clone();
    let rows = app.workers.run(FAMILY, SDL, move || Ok::<_, Error>(screen::rows(&of_work))).await?;
    Ok(Json(json!({"pads": rows})))
}

async fn list_saved(State(app): State<App>) -> Result<Json<Value>> {
    let of_work = app.clone();
    let captures = app.workers.run(FAMILY, FILES, move || of_work.controllers.mappings.captures()).await?;
    let row = |capture: super::mapping_base::Capture| {
        let MappingLine { guid, name, .. } = MappingLine::read(&capture.line)?;
        Some(
            json!({"guid": guid.to_lowercase(), "name": name, "line": capture.line, "served": capture.is_served}),
        )
    };
    let saved: Vec<Value> = captures.into_iter().filter_map(row).collect();
    Ok(Json(json!({"ok": true, "saved": saved, "file": app.controllers.mappings.user_file()})))
}

async fn start(State(app): State<App>) -> Result<Json<Value>> {
    let of_work = app.clone();
    let session = match app.workers.run(FAMILY, SDL, move || Ok::<_, Error>(capture::start(&of_work))).await?
    {
        Ok(session) => session,
        Err(sentence) => return Ok(refusal(&sentence)),
    };
    let mut optional: Vec<&str> =
        STEPS.iter().filter(|step| step.is_optional).map(|step| step.field).collect();
    optional.sort_unstable();
    Ok(Json(json!({
        "ok": true, "session": session.id, "controller": session.name,
        "vendor": super::names::hex(session.pad.vendor), "product": super::names::hex(session.pad.product),
        "guids": session.guids, "nodes": [session.pad.device.0], "steps": STEPS, "optional": optional,
    })))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CommitBody {
    bindings: BTreeMap<String, String>,
    name: String,
}

#[derive(Serialize)]
struct Done {
    ok: bool,
    #[serde(flatten)]
    saved: capture::Saved,
}

async fn commit(State(app): State<App>, JsonBody(body): JsonBody<CommitBody>) -> Result<Json<Value>> {
    let of_work = app.clone();
    let done = app.workers.run(FAMILY, FILES, move || capture::commit(&of_work, &body.bindings, &body.name));
    let saved = match done.await? {
        Ok(saved) => saved,
        Err(sentence) => return Ok(refusal(&sentence)),
    };
    // Guide and Start+Select work at once, and the emulators are set up with what is known now.
    if let Err(error) = super::watch::load_mappings(&app).await {
        log::warn!("the new mapping is used after the next start only: {}", error.words());
    }
    super::request_reprofile(&app);
    Ok(Json(json!(Done { ok: true, saved })))
}

async fn cancel(State(app): State<App>) -> Json<Value> {
    Json(json!({"ok": true, "closed": app.controllers.capture.cancel()}))
}

#[derive(Deserialize)]
struct ForgetBody {
    guid: String,
}

async fn forget(State(app): State<App>, JsonBody(body): JsonBody<ForgetBody>) -> Result<Json<Value>> {
    let of_work = app.clone();
    let forget = move || of_work.controllers.mappings.forget(&body.guid);
    let is_forgotten = app.workers.run(FAMILY, FILES, forget).await?;
    if is_forgotten {
        app.controllers.sdl.forget();
    }
    Ok(Json(json!({"ok": true, "forgotten": is_forgotten})))
}

const NO_INPUT: &str = "no input left";
const DONE: CloseFrame = CloseFrame { code: close_code::NORMAL, reason: Utf8Bytes::from_static("") };

/// Every press of the pad being mapped. The guard of the server has refused the pages of others.
async fn listen(State(app): State<App>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.max_message_size(LONGEST_MESSAGE).on_upgrade(async move |mut socket| {
        let capture = &app.controllers.capture;
        match capture.present() {
            None => {
                let _ = say(&mut socket, "error", json!({"error": ENDED})).await;
            }
            Some(session) => {
                let _ = follow(&app, capture, &session, &mut socket).await;
            }
        }
        let _ = timeout(SEND, socket.send(Message::Close(Some(DONE)))).await;
    })
}

/// `None`: the page is gone, or the server stops.
async fn follow(app: &App, capture: &Capture, session: &Session, socket: &mut WebSocket) -> Option<()> {
    let mut heard = capture.listen();
    let mut presses = Presses::new(&session.pad);
    say(socket, "ready", json!({"session": session.id, "nodes": [session.pad.device.0]})).await?;
    // It may have left before anybody listened: nothing would ever say so.
    if !app.machine.pad_reader.pads().iter().any(|pad| pad.device == session.pad.device) {
        return say(socket, "ended", json!({"reason": NO_INPUT})).await;
    }
    let end = tokio::time::sleep_until(session.end.into());
    tokio::pin!(end);
    let reason = loop {
        tokio::select! {
            () = app.stopping.cancelled() => return None,
            () = session.is_over.cancelled() => break "the mapping has ended",
            () = &mut end => break NO_INPUT,
            // The page only listens: this is its end.
            said = socket.recv() => {
                said?.ok()?;
            }
            event = heard.recv() => match event {
                Ok((device, event)) if device == session.pad.device => match event {
                    PadEvent::Gone => break NO_INPUT,
                    PadEvent::Raw(input) => {
                        let pads = app.machine.pad_reader.pads();
                        if let Some(pad) = pads.into_iter().find(|pad| pad.device == device) {
                            presses.rest = pad.rest;
                        }
                        for press in presses.hear(&input) {
                            say(socket, "input", json!(press)).await?;
                        }
                    }
                    _ => {}
                },
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            },
        }
    };
    say(socket, "ended", json!({"reason": reason})).await
}

async fn say(socket: &mut WebSocket, event: &str, data: Value) -> Option<()> {
    let message = Message::text(json!({"event": event, "data": data}).to_string());
    timeout(SEND, socket.send(message)).await.ok()?.ok()
}
