use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, FromRequestParts, Multipart, State,
        multipart::{MultipartError, MultipartRejection},
    },
    http::{HeaderMap, request::Parts},
    response::Response,
    routing::{get, post},
};
use platform::Rect;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    cascade::{Level, OFF, Offered, Shelf, label_of, name_of},
    drawn,
    hole::{Hole, Size},
    intake::{self, Installed, MOST_BYTES, Received},
    placed::{Declared, Placed, choice, place},
};
use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, text, worker::Slow},
    library,
    server::{
        JsonBody, Path, Query,
        static_files::{Cache, send},
    },
};

const LIMIT: Duration = Duration::from_secs(20);
/// A pack is some thousand pictures.
const PACK_LIMIT: Duration = Duration::from_secs(600);
/// The frame of a form around its file.
const FORM: usize = 64 * 1024;

pub fn routes() -> Router<App> {
    let uploads = Router::new()
        .route("/api/overlays/{system_id}", get(picture).post(upload).delete(delete))
        .route("/api/overlays/{system_id}/consoles/{console_id}", post(upload_console).delete(delete_console))
        .layer(DefaultBodyLimit::max(MOST_BYTES + FORM));
    Router::new()
        .route("/api/overlays/resolve/{system_id}", get(resolve))
        .route("/api/overlays/choices/{system_id}", get(choices).put(choose))
        .route("/api/overlays/measured/{system_id}", post(measured))
        .route("/api/overlays/packs/{system_id}", post(install_pack))
        .route("/api/overlays/{system_id}/slots", get(slots))
        .merge(uploads)
}

/// The system of the address. Refused on a PC that draws no bezel, where these addresses do not exist.
struct System(SystemId);

impl FromRequestParts<App> for System {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        if app.machine.bezel_window.is_none() {
            return Err(Error::not_found("Not Found"));
        }
        let Path(named) = Path::<BTreeMap<String, String>>::from_request_parts(parts, app).await?;
        let system = named.get("system_id").and_then(|id| SystemId::parse(id));
        system.map(Self).ok_or_else(|| Error::bad_request("Invalid system id"))
    }
}

#[derive(Deserialize)]
struct Game {
    #[serde(default)]
    rom: String,
}

/// Only the file name: a folder in it would lead elsewhere.
fn file_name(rom: &str) -> Option<String> {
    Some(text::base_name(rom)).filter(|name| !matches!(*name, "" | "." | "..")).map(str::to_owned)
}

async fn blocking<T: Send + 'static>(
    app: &App,
    work: impl FnOnce(&App) -> Result<T> + Send + 'static,
) -> Result<Json<T>> {
    let of_worker = app.clone();
    app.workers.run("bezels", LIMIT, move || work(&of_worker)).await.map(Json)
}

/// Never a 404: a system without a bezel is a usual answer.
async fn resolve(
    State(app): State<App>,
    System(system): System,
    Query(game): Query<Game>,
) -> Result<Json<Placed>> {
    let look = move |app: &App| Ok(resolved(app, &system, file_name(&game.rom).as_deref()));
    blocking(&app, look).await
}

fn resolved(app: &App, system: &SystemId, rom: Option<&str>) -> Placed {
    place(app, &Shelf::open_anyway(app, system), system, rom, &Declared::read(app, system))
}

#[derive(Serialize)]
struct Choices {
    system_id: SystemId,
    rom: Option<String>,
    /// `null` is automatic.
    current: Option<String>,
    resolved: Placed,
    options: Vec<Offered>,
}

async fn choices(
    State(app): State<App>,
    System(system): System,
    Query(game): Query<Game>,
) -> Result<Json<Choices>> {
    blocking(&app, move |app| {
        let rom = file_name(&game.rom);
        let (current, resolved) =
            (choice(app, &system, rom.as_deref()), resolved(app, &system, rom.as_deref()));
        let options = Shelf::open_anyway(app, &system).offered(rom.as_deref());
        Ok(Choices { system_id: system, rom, current, resolved, options })
    })
    .await
}

#[derive(Deserialize)]
struct Choice {
    rom: String,
    choice: Option<String>,
}

async fn choose(
    State(app): State<App>,
    System(system): System,
    JsonBody(wanted): JsonBody<Choice>,
) -> Result<Json<Value>> {
    blocking(&app, move |app| {
        let rom = file_name(&wanted.rom);
        let key = rom.as_deref().and_then(library::identity);
        let (Some(rom), Some(key)) = (rom, key) else {
            return Err(Error::bad_request("A choice belongs to a game"));
        };
        let is_there = |choice: &String| {
            let offered = Shelf::open_anyway(app, &system).offered(Some(&rom));
            choice == OFF || offered.iter().any(|bezel| bezel.id == *choice)
        };
        if !wanted.choice.as_ref().is_none_or(is_there) {
            return Err(Error::not_found("No such bezel for this game"));
        }
        app.bezels.choices.change(|choices| {
            let mut games =
                choices.get(system.as_str()).and_then(Value::as_object).cloned().unwrap_or_default();
            // Automatic is not written down: the answer changes when a pack comes.
            match wanted.choice {
                Some(choice) => games.insert(key, choice.into()),
                None => games.remove(&key),
            };
            if games.is_empty() {
                choices.remove(system.as_str());
            } else {
                choices.insert(system.to_string(), games.into());
            }
            Ok(())
        })?;
        let current = choice(app, &system, Some(&rom));
        Ok(json!({"ok": true, "current": current, "resolved": resolved(app, &system, Some(&rom))}))
    })
    .await
}

#[derive(Deserialize)]
struct Measure {
    announced: Map<String, Value>,
    measured: Map<String, Value>,
    window: Map<String, Value>,
    console: Option<String>,
}

/// A part of a pixel is dropped.
fn pixels(place: &Map<String, Value>, name: &str) -> Option<i32> {
    let length = place.get(name)?.as_f64()?.trunc();
    (length.abs() < f64::from(i32::MAX)).then_some(length as i32)
}

fn rect(place: &Map<String, Value>) -> Option<Rect> {
    let length = |name| pixels(place, name).and_then(|length| u32::try_from(length).ok());
    Some(Rect { x: pixels(place, "x")?, y: pixels(place, "y")?, w: length("w")?, h: length("h")? })
}

async fn measured(
    State(app): State<App>,
    System(system): System,
    JsonBody(measure): JsonBody<Measure>,
) -> Result<Json<Value>> {
    blocking(&app, move |app| {
        let length = |name| pixels(&measure.window, name).and_then(|length| u32::try_from(length).ok());
        let window = (length("w").filter(|w| *w > 0), length("h").filter(|h| *h > 0));
        let (Some(announced), Some(seen), (Some(w), Some(h))) =
            (rect(&measure.announced), rect(&measure.measured), window)
        else {
            return Err(Error::bad_request("Malformed measurement"));
        };
        let answer =
            |reason: Option<&str>| json!({"ok": true, "applied": reason.is_none(), "reason": reason});
        if !drawn::is_plausible(&seen, Size { w, h }) {
            return Ok(answer(Some("implausible")));
        }
        let shelf = Shelf::open_anyway(app, &system);
        let console = measure.console.filter(|console| !console.is_empty());
        // It becomes a key of the player's file.
        if console.as_ref().is_some_and(|console| shelf.console_png(console).is_err()) {
            return Err(Error::bad_request("No such console for this system"));
        }
        let is_new = drawn::learn(app, &shelf, system.as_str(), console.as_deref(), &announced, seen)?;
        Ok(answer((!is_new).then_some("within tolerance")))
    })
    .await
}

#[derive(Deserialize)]
struct Pack {
    source: PathBuf,
}

async fn install_pack(
    State(app): State<App>,
    System(system): System,
    JsonBody(pack): JsonBody<Pack>,
) -> Result<Json<Installed>> {
    let of_worker = app.clone();
    let install = move || {
        let into = Shelf::new(&of_worker, &system, Vec::new()).games_folder();
        intake::install_pack(&of_worker, &system, &pack.source, &into)
    };
    app.workers.run_slow(Slow::Installs, PACK_LIMIT, install).await.map(Json)
}

/// One bezel a system can have, there or not: a manager must show what is missing.
#[derive(Serialize)]
struct Slot {
    level: Level,
    console: Option<String>,
    label: String,
    filename: String,
    #[serde(flatten)]
    of_console: Option<ConsoleSlot>,
    present: bool,
    asset: Option<String>,
    hole: Option<Hole>,
    ratio: Option<String>,
}

#[derive(Serialize)]
struct ConsoleSlot {
    extensions: Vec<String>,
    /// What the console draws, to be compared with `ratio` before a game shows the difference.
    expected_ratio: Option<String>,
}

async fn slots(State(app): State<App>, System(system): System) -> Result<Json<Value>> {
    blocking(&app, move |app| {
        let shelf = Shelf::open(app, &system)?;
        let slots = every_slot(app, &shelf, &system)?;
        Ok(json!({"system_id": system, "slots": slots}))
    })
    .await
}

fn every_slot(app: &App, shelf: &Shelf, system: &SystemId) -> Result<Vec<Slot>> {
    let slot = |level, png: PathBuf, label: &str| {
        let present = png.is_file();
        let hole = Hole::of_file(app, &png);
        Slot {
            level,
            console: None,
            label: label.to_owned(),
            filename: name_of(&png),
            of_console: None,
            present,
            asset: present.then(|| shelf.address(&png)),
            hole,
            ratio: hole.map(|hole| drawn::ratio(hole.w, hole.h)),
        }
    };
    let mut slots = vec![slot(Level::System, shelf.system_png(), system.as_str())];
    for console in &shelf.consoles {
        let (extensions, expected_ratio) = (console.extensions.clone(), console.ratio.clone());
        slots.push(Slot {
            console: Some(console.id.clone()),
            of_console: Some(ConsoleSlot { extensions, expected_ratio }),
            ..slot(Level::Console, shelf.console_png(&console.id)?, label_of(console))
        });
    }
    Ok(slots)
}

async fn picture(State(app): State<App>, System(system): System, headers: HeaderMap) -> Result<Response> {
    let png = Shelf::new(&app, &system, Vec::new()).system_png();
    let answer = send(png, Cache::Ask, &headers).await;
    if answer.status() == axum::http::StatusCode::NOT_FOUND {
        return Err(Error::not_found("No overlay for this system"));
    }
    Ok(answer)
}

/// Taken as a result: Axum's own refusal is plain text.
type Form = std::result::Result<Multipart, MultipartRejection>;

async fn upload(State(app): State<App>, System(system): System, form: Form) -> Result<Json<Received>> {
    let bytes = file_in(form).await?;
    blocking(&app, move |app| intake::receive(Shelf::new(app, &system, Vec::new()).system_png(), &bytes))
        .await
}

#[derive(Deserialize)]
struct Console {
    console_id: String,
}

async fn upload_console(
    State(app): State<App>,
    System(system): System,
    Path(named): Path<Console>,
    form: Form,
) -> Result<Json<Received>> {
    let png = console_png(&app, system, named).await?;
    let bytes = file_in(form).await?;
    blocking(&app, move |_| intake::receive(png, &bytes)).await
}

async fn console_png(app: &App, system: SystemId, named: Console) -> Result<PathBuf> {
    let look = move |app: &App| Shelf::open(app, &system)?.console_png(&named.console_id);
    blocking(app, look).await.map(|Json(png)| png)
}

/// The field `file`.
async fn file_in(form: Form) -> Result<Vec<u8>> {
    let mut form = form
        .map_err(|error| Error::invalid(format!("The request is not understood: {}", error.body_text())))?;
    let refused = |error: MultipartError| match error.status() {
        axum::http::StatusCode::PAYLOAD_TOO_LARGE => intake::too_large(),
        status => Error::refused(status, error.body_text()),
    };
    while let Some(field) = form.next_field().await.map_err(refused)? {
        if field.name() != Some("file") {
            continue;
        }
        if field.content_type() != Some("image/png") {
            return Err(Error::bad_request("Only PNG images are accepted"));
        }
        return Ok(field.bytes().await.map_err(refused)?.to_vec());
    }
    Err(Error::invalid("The request is not understood: no file"))
}

async fn delete(State(app): State<App>, System(system): System) -> Result<Json<Value>> {
    let png = Shelf::new(&app, &system, Vec::new()).system_png();
    remove(&app, png).await
}

async fn delete_console(
    State(app): State<App>,
    System(system): System,
    Path(named): Path<Console>,
) -> Result<Json<Value>> {
    let png = console_png(&app, system, named).await?;
    remove(&app, png).await
}

async fn remove(app: &App, png: PathBuf) -> Result<Json<Value>> {
    blocking(app, move |_| match std::fs::remove_file(png) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Error::not_found("No overlay to delete"))
        }
        Err(error) => Err(error.into()),
        Ok(()) => Ok(json!({"ok": true})),
    })
    .await
}
