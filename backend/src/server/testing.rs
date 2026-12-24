//! A whole server on a temporary folder and a fake PC, asked without a port. For the tests of the features.

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use platform::{Os, fake::Controls, roots::Roots};
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use crate::{App, foundation::config::Config, server};

pub struct TestServer {
    pub app: App,
    pub folder: TempDir,
    router: Router,
}

pub struct TestAnswer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl TestAnswer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }
}

impl TestServer {
    pub fn start() -> Self {
        Self::on(Os::Linux)
    }

    /// The folder is `data/` for the player and `program/` for the program, both empty.
    pub fn on(system: Os) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let roots =
            Roots { root: place("program"), data: place("data"), state: place("state"), home: place("home") };
        for path in [&roots.root, &roots.data, &roots.state, &roots.home] {
            std::fs::create_dir(path).unwrap();
        }
        let machine = platform::fake(&roots.data, system);
        let app = App::new(roots, Config::from(|_| None, "v1.2.3"), machine);
        app.paths.create_folders().unwrap();
        Self { router: server::router(app.clone()), app, folder }
    }

    pub fn pc(&self) -> Arc<Controls> {
        self.app.machine.fake.clone().unwrap()
    }

    pub async fn get(&self, path: &str) -> TestAnswer {
        self.ask(Method::GET, path, &[], Vec::new()).await
    }

    pub async fn post(&self, path: &str, body: Value) -> TestAnswer {
        self.ask(Method::POST, path, &[], body.to_string().into()).await
    }

    pub async fn ask(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> TestAnswer {
        let mut request = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:8765");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body)).unwrap();
        let (parts, body) = self.router.clone().oneshot(request).await.unwrap().into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        TestAnswer { status: parts.status, headers: parts.headers, body }
    }
}
