//! One server on one sandbox, for the recordings of a group.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, HeaderName, HeaderValue, Request},
};
use backend::{App, boot, fake_setup, foundation::config::Config, server};
use futures_util::StreamExt;
use platform::{Os, fake::Controls, roots::Roots};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::{sync::broadcast::Receiver, time::timeout};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};
use tower::ServiceExt;

use crate::{
    compare::{are_files_as_recorded, contains_in_order},
    marks::Marker,
    recording::{Preparation, Recording, Upload},
};

/// The port the present server was recorded on. Nothing listens there: the guard only compares with it.
const PORT: u16 = 18799;
/// For the events of an answer, and for the steps of the start.
const PATIENCE: Duration = Duration::from_secs(5);
/// The server looks at the BIOS folder every five seconds, and the first look may come before the grid.
const BIOS_PATIENCE: Duration = Duration::from_secs(20);
/// After the last expected message: enough for one too many, or for the server to leave.
const QUIET: Duration = Duration::from_millis(250);
/// After the last expected event, for one nobody expects. A later one is told with the next request.
const AFTERTHOUGHT: Duration = Duration::from_millis(50);
/// The one group that asks for the pictures the server copies in the background.
const PICTURES_GROUP: &str = "media";
/// Those that start `gamecore-setup`.
const INSTALLER_GROUPS: [&str; 2] = ["update", "web"];
const LONG_TEXT: usize = 4096;

pub struct Answer {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Value,
    pub events: Vec<Value>,
    pub files: BTreeMap<String, Value>,
}

pub struct Server {
    app: App,
    router: Router,
    contract: PathBuf,
    group: String,
    /// Those of `fake-pc.json` that this group has.
    pads: Value,
    events: Receiver<Arc<str>>,
    /// As the last request left them.
    files: BTreeMap<String, Vec<u8>>,
    marks: Marker,
    saved: BTreeMap<String, String>,
    folder: TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.app.stopping.cancel();
    }
}

impl Server {
    pub async fn start(contract: &Path, system: Os, first: &Recording) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let work = folder.path().join("work");
        make_sandbox(contract, &work, system);
        install(&work, first.group.as_deref().unwrap_or_default());
        let place = |name: &str| work.join(name);
        let data = place("data");
        for step in &first.prepare {
            prepare(step, contract, &data);
        }

        let mut marks = Marker::default();
        for (path, mark) in [
            (&data, "<DATA>"),
            (&place("home"), "<HOME>"),
            (&place("code"), "<CODE>"),
            (&work, "<WORK>"),
            (&contract.to_owned(), "<CONTRACT>"),
            (&PathBuf::from(env!("CARGO_BIN_EXE_gamecore")), "<GAME>"),
        ] {
            marks.add(&path.to_string_lossy(), mark);
        }
        marks.add("fake-game", "<GAME_ARGS>");
        marks.add(&format!(":{PORT}"), ":<PORT>");
        let saved = BTreeMap::from([("DATA".to_owned(), data.to_string_lossy().into_owned())]);

        let roots =
            Roots { root: place("code"), data: data.clone(), state: place("state"), home: place("home") };
        let version = fs::read_to_string(roots.root.join("VERSION")).unwrap_or_default();
        let port = |name: &str| (name == "GAMECORE_BACKEND_PORT").then(|| PORT.to_string());
        let app =
            App::new(roots, Config::from(port, &version), platform::fake(&data, system)).without_network();
        let pads = pads_of(contract, first);
        pc(&app).happen("pads-connected", &pads).unwrap();
        let mut files = read_files(&work);
        app.paths.create_folders().unwrap();
        let mut events = app.events.subscribe();
        boot::prepare(&app).await.unwrap();
        tokio::spawn(boot::watch(app.clone()));
        let end = Instant::now() + PATIENCE;
        while app.boot.report().1["steps"].to_string().contains("pending") && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let group = first.group.clone().unwrap_or_default();
        if !is_start_recorded(contract, &group) {
            files = read_files(&work);
            while events.try_recv().is_ok() {}
        }
        let router = server::router(app.clone());
        let contract = contract.to_owned();
        Self { app, router, contract, group, pads, events, files, marks, saved, folder }
    }

    pub async fn replay(&mut self, recording: &Recording) -> Answer {
        let (status, headers, body) = if recording.request.method == "WEBSOCKET" {
            self.listen(recording).await
        } else {
            self.ask(recording).await
        };
        for (name, field) in &recording.save {
            let value = match field.as_str() {
                "cookie" => headers["set-cookie"].split(';').next().unwrap().to_owned(),
                field => body[field].as_str().map_or_else(|| body[field].to_string(), str::to_owned),
            };
            self.marks.add(&value, &format!("<{name}>"));
            self.saved.insert(name.clone(), value);
        }
        let events = self.wait_for_events(recording).await;
        let files = self.wait_for_files(recording).await;
        Answer {
            status,
            headers: headers
                .into_iter()
                .map(|(name, value)| (name, self.marks.text(&hide_cookie(&value))))
                .collect(),
            body: self.marks.value(&body),
            events,
            files,
        }
    }

    async fn ask(&self, recording: &Recording) -> (u16, BTreeMap<String, String>, Value) {
        let asked = &recording.request;
        let mut request = Request::builder().method(asked.method.as_str()).uri(self.fill(&asked.path));
        let mut bytes = match &asked.body {
            Value::Null => Vec::new(),
            Value::String(text) => self.fill(text).into(),
            body => self.fill_with(&body.to_string(), in_json).into(),
        };
        let mut headers = asked.headers.clone();
        headers.entry("host".to_owned()).or_insert(format!("127.0.0.1:{PORT}"));
        if let Some(upload) = &asked.upload {
            let kind;
            (bytes, kind) = multipart(&self.contract, upload);
            headers.insert("content-type".to_owned(), kind);
        } else if !bytes.is_empty() {
            headers.entry("content-type".to_owned()).or_insert("application/json".to_owned());
        }
        for (name, value) in &headers {
            request = request.header(name, self.fill(value));
        }
        let answer = self.router.clone().oneshot(request.body(Body::from(bytes)).unwrap()).await.unwrap();
        let (parts, body) = answer.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        let headers = kept_headers(&parts.headers);
        let body = describe_body(&bytes, headers.get("content-type").map_or("", String::as_str));
        (parts.status.as_u16(), headers, body)
    }

    /// Through a real connection: only that can be a websocket.
    async fn listen(&self, recording: &Recording) -> (u16, BTreeMap<String, String>, Value) {
        let listener = server::listen(0).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(server::serve(listener, self.app.clone()));
        let mut request = format!("ws://{address}{}", recording.request.path).into_client_request().unwrap();
        let mut headers = recording.request.headers.clone();
        headers.entry("host".to_owned()).or_insert(format!("127.0.0.1:{PORT}"));
        for (name, value) in headers {
            let name: HeaderName = name.parse().unwrap();
            request.headers_mut().insert(name, value.parse().unwrap());
        }
        let mut socket = match connect_async(request).await {
            Ok((socket, _)) => socket,
            Err(tokio_tungstenite::tungstenite::Error::Http(refused)) => {
                let status = refused.status().as_u16();
                let body = json!({"closed": 1006, "messages": []});
                return (status, BTreeMap::new(), body);
            }
            Err(error) => panic!("{}: {error}", recording.file),
        };
        let wanted = recording.body["messages"].as_array().map_or(0, Vec::len);
        let mut messages = Vec::new();
        let closed = loop {
            let limit = if messages.len() < wanted { PATIENCE } else { QUIET };
            match timeout(limit, socket.next()).await {
                // We are the one who leaves.
                Err(_) => break 1000,
                Ok(Some(Ok(Message::Text(text)))) => {
                    messages.push(serde_json::from_str::<Value>(&text).unwrap());
                    if messages.len() == 1 && recording.pads.is_some() {
                        self.press();
                    }
                }
                Ok(Some(Ok(Message::Close(frame)))) => break frame.map_or(1005, |frame| frame.code.into()),
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(_)) | None) => break 1006,
            }
        };
        pc(&self.app).happen("pads-connected", &self.pads).unwrap();
        (101, BTreeMap::new(), json!({"closed": closed, "messages": messages}))
    }

    /// `invent_capture` of `contract/python/serve.py`: A, then the left stick, then nothing more comes.
    fn press(&self) {
        for input in [
            json!({"pad": 1, "kind": "button", "index": 0, "value": 1}),
            json!({"pad": 1, "kind": "button", "index": 0, "value": 0}),
            json!({"pad": 1, "kind": "axis", "index": 0, "value": i16::MAX}),
        ] {
            pc(&self.app).happen("pad-input", &input).unwrap();
        }
        pc(&self.app).happen("pads-connected", &json!({"pads": []})).unwrap();
    }

    /// Those sent since the last request. Waits for the recorded ones, no longer than they take.
    async fn wait_for_events(&mut self, recording: &Recording) -> Vec<Value> {
        let ends = |event: &Value| event["event"].as_str().is_some_and(|name| name.ends_with(":done"));
        if recording.events.iter().any(ends) {
            let bin = self.app.paths.roots().root.join("bin");
            if bin.is_dir() {
                fs::write(bin.join(fake_setup::MAY_END), "").unwrap();
            }
        }
        let mut sent = Vec::new();
        let end = tokio::time::Instant::now() + PATIENCE;
        let is_shape_enough = recording.compare.is_some();
        loop {
            while let Ok(frame) = self.events.try_recv() {
                sent.push(self.marks.value(&serde_json::from_str(&frame).unwrap()));
            }
            if contains_in_order(&sent, &recording.events, is_shape_enough) {
                if !recording.only_reads() {
                    tokio::time::sleep(AFTERTHOUGHT).await;
                    while let Ok(frame) = self.events.try_recv() {
                        sent.push(self.marks.value(&serde_json::from_str(&frame).unwrap()));
                    }
                }
                return sent;
            }
            match tokio::time::timeout_at(end, self.events.recv()).await {
                Ok(Ok(frame)) => sent.push(self.marks.value(&serde_json::from_str(&frame).unwrap())),
                _ => return sent,
            }
        }
    }

    /// Those changed since the last request. Waits for the recorded ones: some are written after the answer.
    async fn wait_for_files(&mut self, recording: &Recording) -> BTreeMap<String, Value> {
        let has_bios = recording.files.contains_key("config/bios-folder.json");
        let end = Instant::now() + if has_bios { BIOS_PATIENCE } else { PATIENCE };
        loop {
            let now = read_files(&self.folder.path().join("work"));
            let changed = self.changed_files(&now);
            if are_files_as_recorded(recording, &changed) || Instant::now() > end {
                self.files = now;
                return changed;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn changed_files(&self, now: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Value> {
        let mut changed = BTreeMap::new();
        for name in self.files.keys().chain(now.keys()) {
            let is_picture = name.starts_with("emu/covers/");
            if is_picture && (self.group != PICTURES_GROUP || name.ends_with(".miss")) {
                continue;
            }
            match (self.files.get(name), now.get(name)) {
                (was, Some(bytes)) if was != Some(bytes) => {
                    let described = describe_file(name, bytes);
                    changed.insert(self.marks.text(name), self.marks.value(&described));
                }
                (Some(_), None) => {
                    changed.insert(self.marks.text(name), Value::Null);
                }
                _ => {}
            }
        }
        changed
    }

    /// Puts the saved values where the request names them: `{newProfile}`.
    fn fill(&self, text: &str) -> String {
        self.fill_with(text, str::to_owned)
    }

    fn fill_with(&self, text: &str, spelled: impl Fn(&str) -> String) -> String {
        let put = |text: String, (name, value): (&String, &String)| {
            text.replace(&format!("{{{name}}}"), &spelled(value))
        };
        self.saved.iter().fold(text.to_owned(), put)
    }
}

/// As it is between two quotes: a path of Windows is full of what JSON escapes.
fn in_json(text: &str) -> String {
    json!(text).to_string().trim_matches('"').to_owned()
}

fn pc(app: &App) -> &Controls {
    app.machine.fake.as_deref().unwrap()
}

/// As `pads-connected` takes them.
fn pads_of(contract: &Path, first: &Recording) -> Value {
    let facts = read_json(&contract.join("fake-pc.json"));
    let mut pads = facts["pads"].as_array().cloned().unwrap_or_default();
    if let Some(names) = &first.pads {
        pads.retain(|pad| names.iter().any(|name| pad["name"] == name.as_str()));
        assert_eq!(pads.len(), names.len(), "a pad that fake-pc.json does not have");
    }
    json!({"pads": pads})
}

/// Whether the first request of the group also carries what the start changed.
fn is_start_recorded(contract: &Path, group: &str) -> bool {
    let requests = read_json(&contract.join("requests.json"));
    let groups = requests["groups"].as_array().unwrap();
    groups.iter().any(|known| known["name"] == group && known["filesFromStart"] == true)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// By `contract/make-sandbox.mjs`; without it, empty folders. The game behind the tiles is our own.
fn make_sandbox(contract: &Path, work: &Path, system: Os) {
    let maker = contract.join("make-sandbox.mjs");
    if maker.exists() {
        // The folder first: the maker takes itself for the program when its own path is.
        let options =
            json!({"system": system, "game": {"path": env!("CARGO_BIN_EXE_gamecore"), "args": "fake-game"}});
        let maker = maker.canonicalize().unwrap();
        let maker = maker.to_str().unwrap();
        // Node knows neither a drive letter in an import, nor the long form of Windows.
        let maker = maker.strip_prefix(r"\\?\").unwrap_or(maker);
        let program = "const [out, maker, options] = process.argv.slice(1);\
            const { pathToFileURL } = await import('node:url');\
            (await import(pathToFileURL(maker))).makeSandbox(out, JSON.parse(options))";
        let made = Command::new("node")
            .args(["--input-type=module", "-e", program])
            .args([work.to_str().unwrap(), maker, &options.to_string()])
            .output()
            .expect("the contract tests need Node");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    }
    for name in ["data", "code", "home", "state"] {
        fs::create_dir_all(work.join(name)).unwrap();
    }
}

/// What an installed GameCore has beside the folders of the sandbox: the packs of this version, already
/// brought to the grid, and the program that installs.
fn install(work: &Path, group: &str) {
    let code = work.join("code");
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("../catalog");
    // Those the recorded servers had.
    for pack in ["nes", "ppsspp"] {
        copy_folder(&catalog.join(pack), &code.join("catalog").join(pack));
    }
    fs::copy(catalog.join("CATALOG_VERSION"), code.join("catalog/CATALOG_VERSION")).unwrap();
    let version = fs::read_to_string(code.join("VERSION")).unwrap_or_default();
    let delivered = json!({"version": Config::from(|_| None, &version).version});
    let config = work.join("data/config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("update.json"), delivered.to_string()).unwrap();
    if INSTALLER_GROUPS.contains(&group) {
        let program = Path::new(env!("CARGO_BIN_EXE_gamecore"));
        let installer = code.join("bin").join(format!("gamecore-setup{}", std::env::consts::EXE_SUFFIX));
        fs::create_dir_all(installer.parent().unwrap()).unwrap();
        // It plays the installer under that name. A copy only when the folders are on two disks.
        fs::hard_link(program, &installer).or_else(|_| fs::copy(program, &installer).map(drop)).unwrap();
    }
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn prepare(step: &Preparation, contract: &Path, data: &Path) {
    match step {
        Preparation::Remove { remove } => {
            let path = data.join(remove);
            if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.unwrap();
        }
        Preparation::Copy { copy, to } => {
            fs::copy(contract.join("sandbox").join(copy), data.join(to)).unwrap();
        }
        Preparation::Write { write, text } => {
            let path = data.join(write);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }
}

/// Every file a request may change. Logs carry the time in their names, the routes say what the database
/// holds, and `gamecontrollerdb.txt` is made again from the player's own.
fn read_files(work: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for (root, prefix) in [(work.join("data"), ""), (work.join("home"), "~/")] {
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let kind = entry.file_type().unwrap();
                let name = entry.path().strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file()
                    && !name.starts_with("logs/")
                    && !name.ends_with(".db")
                    // Being written at this very moment.
                    && !name.ends_with(".gamecore-tmp")
                    && !name.ends_with(".db-journal")
                    && !name.ends_with("gamecontrollerdb.txt")
                {
                    files.insert(format!("{prefix}{name}"), fs::read(entry.path()).unwrap_or_default());
                }
            }
        }
    }
    files
}

fn summary(bytes: &[u8]) -> Value {
    let sum: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    json!({"sha256": sum, "bytes": bytes.len()})
}

fn describe_file(name: &str, bytes: &[u8]) -> Value {
    let json = if name.ends_with(".json") { serde_json::from_slice(bytes).ok() } else { None };
    json.unwrap_or_else(|| summary(bytes))
}

fn describe_body(bytes: &[u8], kind: &str) -> Value {
    if bytes.is_empty() {
        Value::Null
    } else if kind.contains("json") {
        serde_json::from_slice(bytes).unwrap()
    } else if (kind.starts_with("text/") || kind.contains("javascript")) && bytes.len() < LONG_TEXT {
        String::from_utf8_lossy(bytes).into()
    } else {
        summary(bytes)
    }
}

fn kept_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    let keep = |(name, value): (&HeaderName, &HeaderValue)| {
        let value = value.to_str().unwrap();
        let value = match name.as_str() {
            "etag" => "<ETAG>".to_owned(),
            // Axum writes `GET,HEAD`, which says the same.
            "allow" => value.replace(", ", ",").replace(',', ", "),
            _ => value.to_owned(),
        };
        (name.as_str().to_owned(), value)
    };
    headers.iter().map(keep).collect()
}

/// Only once the answer was read: the next request sends the cookie back.
fn hide_cookie(value: &str) -> String {
    let secret = regex::Regex::new(r#"^(gc_session=)[^;"]{20,};"#).unwrap();
    let date = regex::Regex::new("(?i)expires=[^;]*").unwrap();
    date.replace(&secret.replace(value, "${1}<COOKIE>;"), "expires=<DATE>").into_owned()
}

/// As `record.mjs` sends it.
fn multipart(contract: &Path, upload: &Upload) -> (Vec<u8>, String) {
    let field = upload.field.as_deref().unwrap_or("file");
    let head = format!(
        "--sandbox-boundary\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{}\"\r\n\
         Content-Type: {}\r\n\r\n",
        upload.name, upload.kind
    );
    let file = fs::read(contract.join("sandbox/uploads").join(&upload.name)).unwrap();
    let bytes = [head.as_bytes(), &file, b"\r\n--sandbox-boundary--\r\n"].concat();
    (bytes, "multipart/form-data; boundary=sandbox-boundary".to_owned())
}
