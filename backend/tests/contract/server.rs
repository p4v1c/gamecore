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
use backend::{App, boot, foundation::config::Config, server};
use futures_util::StreamExt;
use platform::{Os, roots::Roots};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::{sync::broadcast::Receiver, time::timeout};
use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};
use tower::ServiceExt;

use crate::{
    compare::contains_in_order,
    marks::Marker,
    recording::{Preparation, Recording, Upload},
};

/// The port the present server was recorded on. Nothing listens there: the guard only compares with it.
const PORT: u16 = 18799;
/// For the events of an answer, and for the steps of the start.
const PATIENCE: Duration = Duration::from_secs(5);
const LONG_TEXT: usize = 4096;

pub enum Replayed {
    /// Its package is not written yet.
    NotReady,
    Answered(Answer),
}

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
        marks.add(&format!(":{PORT}"), ":<PORT>");
        let saved = BTreeMap::from([("DATA".to_owned(), data.to_string_lossy().into_owned())]);

        let roots =
            Roots { root: place("code"), data: data.clone(), state: place("state"), home: place("home") };
        let version = fs::read_to_string(roots.root.join("VERSION")).unwrap_or_default();
        let port = |name: &str| (name == "GAMECORE_BACKEND_PORT").then(|| PORT.to_string());
        let app = App::new(roots, Config::from(port, &version), platform::fake(&data, system));
        let files = read_files(&work);
        app.paths.create_folders().unwrap();
        let events = app.events.subscribe();
        boot::prepare(&app).await.unwrap();
        tokio::spawn(boot::watch(app.clone()));
        let end = Instant::now() + PATIENCE;
        while app.boot.report().1["steps"].to_string().contains("pending") && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let router = server::router(app.clone());
        Self { app, router, contract: contract.to_owned(), events, files, marks, saved, folder }
    }

    pub async fn replay(&mut self, recording: &Recording) -> Replayed {
        let answer = if recording.request.method == "WEBSOCKET" {
            self.listen(recording).await
        } else {
            self.ask(recording).await
        };
        let Some((status, headers, body)) = answer else { return Replayed::NotReady };
        for (name, field) in &recording.save {
            let value = match field.as_str() {
                "cookie" => headers["set-cookie"].split(';').next().unwrap().to_owned(),
                field => body[field].as_str().map_or_else(|| body[field].to_string(), str::to_owned),
            };
            self.marks.add(&value, &format!("<{name}>"));
            self.saved.insert(name.clone(), value);
        }
        let events = self.wait_for_events(recording).await;
        let files = self.changed_files();
        Replayed::Answered(Answer {
            status,
            headers: headers.into_iter().map(|(name, value)| (name, self.marks.text(&value))).collect(),
            body: self.marks.value(&body),
            events,
            files,
        })
    }

    async fn ask(&self, recording: &Recording) -> Option<(u16, BTreeMap<String, String>, Value)> {
        let asked = &recording.request;
        let mut request = Request::builder().method(asked.method.as_str()).uri(self.fill(&asked.path));
        let mut bytes = match &asked.body {
            Value::Null => Vec::new(),
            Value::String(text) => self.fill(text).into(),
            body => self.fill(&body.to_string()).into(),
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
        let is_ready = !body["detail"].as_str().is_some_and(|text| text.contains("is not ready yet"));
        is_ready.then_some((parts.status.as_u16(), headers, body))
    }

    /// Through a real connection: only that can be a websocket.
    async fn listen(&self, recording: &Recording) -> Option<(u16, BTreeMap<String, String>, Value)> {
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
                return (status != 503).then_some((status, BTreeMap::new(), body));
            }
            Err(error) => panic!("{}: {error}", recording.file),
        };
        let wanted = recording.body["messages"].as_array().map_or(0, Vec::len);
        let mut messages = Vec::new();
        while messages.len() < wanted {
            let Ok(Some(Ok(message))) = timeout(PATIENCE, socket.next()).await else { break };
            if message.is_text() {
                messages.push(serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap());
            }
        }
        // The recorder closed it, which is what 1000 says.
        Some((101, BTreeMap::new(), json!({"closed": 1000, "messages": messages})))
    }

    /// Those sent since the last request. Waits for the recorded ones, no longer than they take.
    async fn wait_for_events(&mut self, recording: &Recording) -> Vec<Value> {
        let mut sent = Vec::new();
        let end = tokio::time::Instant::now() + PATIENCE;
        let is_shape_enough = recording.compare.is_some();
        loop {
            while let Ok(frame) = self.events.try_recv() {
                sent.push(self.marks.value(&serde_json::from_str(&frame).unwrap()));
            }
            if contains_in_order(&sent, &recording.events, is_shape_enough) {
                return sent;
            }
            match tokio::time::timeout_at(end, self.events.recv()).await {
                Ok(Ok(frame)) => sent.push(self.marks.value(&serde_json::from_str(&frame).unwrap())),
                _ => return sent,
            }
        }
    }

    fn changed_files(&mut self) -> BTreeMap<String, Value> {
        let now = read_files(&self.folder.path().join("work"));
        let mut changed = BTreeMap::new();
        for name in self.files.keys().chain(now.keys()) {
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
        self.files = now;
        changed
    }

    /// Puts the saved values where the request names them: `{newProfile}`.
    fn fill(&self, text: &str) -> String {
        self.saved
            .iter()
            .fold(text.to_owned(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
    }
}

/// By `contract/make-sandbox.mjs`; without it, empty folders. The game behind the tiles is our own.
fn make_sandbox(contract: &Path, work: &Path, system: Os) {
    let maker = contract.join("make-sandbox.mjs");
    if maker.exists() {
        // The folder first: the maker takes itself for the program when its own path is.
        let options =
            json!({"system": system, "game": {"path": env!("CARGO_BIN_EXE_gamecore"), "args": "fake-game"}});
        let maker = maker.canonicalize().unwrap();
        let program = "const [out, maker, options] = process.argv.slice(1);\
            (await import(maker)).makeSandbox(out, JSON.parse(options))";
        let made = Command::new("node")
            .args(["--input-type=module", "-e", program])
            .args([work.to_str().unwrap(), maker.to_str().unwrap(), &options.to_string()])
            .output()
            .expect("the contract tests need Node");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    }
    for name in ["data", "code", "home", "state"] {
        fs::create_dir_all(work.join(name)).unwrap();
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

/// Every file a request may change. Logs carry the time in their names, and the routes say what the
/// database holds.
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
                    && !name.ends_with(".db-journal")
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
    let secret = regex::Regex::new(r#"=[^;"]{20,};"#).unwrap();
    let date = regex::Regex::new("(?i)expires=[^;]*").unwrap();
    let keep = |(name, value): (&HeaderName, &HeaderValue)| {
        let value = value.to_str().unwrap();
        let value = match name.as_str() {
            "etag" => "<ETAG>".to_owned(),
            // Axum writes `GET,HEAD`, which says the same.
            "allow" => value.replace(", ", ",").replace(',', ", "),
            "set-cookie" => date.replace(&secret.replace(value, "=<COOKIE>;"), "expires=<DATE>").into_owned(),
            _ => value.to_owned(),
        };
        (name.as_str().to_owned(), value)
    };
    headers.iter().map(keep).collect()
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
