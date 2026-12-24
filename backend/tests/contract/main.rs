//! Replays the recordings of the present (Python) server on this one. docs/architecture, "Contract".
//!
//! Keys may be added to an answer; none may be missing or changed, but for what a file of
//! `contract/differences.d/` says. A route whose package is not written yet is counted and skipped, unless
//! `GAMECORE_CONTRACT=strict`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod compare;
mod marks;
mod recording;
mod server;

use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use platform::Os;

use compare::differences;
use recording::Accepted;
use server::Replayed;

/// `contract/`, or the folder of `GAMECORE_CONTRACT_DIR`: recordings that are not merged yet.
fn contract() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract");
    env::var_os("GAMECORE_CONTRACT_DIR").map_or(here, PathBuf::from)
}

fn is_strict() -> bool {
    env::var("GAMECORE_CONTRACT").is_ok_and(|mode| mode == "strict")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn linux_answers_as_it_did() {
    replay("linux", Os::Linux).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn windows_answers_as_it_did() {
    replay("windows", Os::Windows).await;
}

async fn replay(name: &str, system: Os) {
    let mut accepted = Accepted::read(&contract().join("differences.d"), name);
    let mut faults = Vec::new();
    let (mut same, mut listed, mut waiting) = (0, 0, Vec::new());

    for recordings in recording::groups(&contract().join("recordings").join(name)) {
        let mut server = server::Server::start(&contract(), system, &recordings[0]).await;
        let mut is_state_lost = false;
        for recording in &recordings {
            let found = match server.replay(recording).await {
                Replayed::NotReady => {
                    // What it should have written is missing for all that follow.
                    is_state_lost |= !recording.only_reads();
                    waiting.push(recording.file.clone());
                    continue;
                }
                Replayed::Answered(found) => differences(recording, &found),
            };
            match accepted.judge(&recording.file, &found) {
                Ok(true) => listed += 1,
                Ok(false) => same += 1,
                // Perhaps only because of the request before: said, not refused.
                Err(fault) if is_state_lost => {
                    let _ = writeln!(io::stderr(), "after a request that is not written yet: {fault}");
                    waiting.push(recording.file.clone());
                }
                Err(fault) => faults.push(fault),
            }
        }
    }
    // Past the test harness, which hides what a green test prints: nothing compared must not look like all well.
    let _ = writeln!(
        io::stderr(),
        "contract, {name}: {same} the same, {listed} with a listed difference, {} not written yet",
        waiting.len()
    );
    if is_strict() {
        if same + listed + waiting.len() == 0 {
            faults.push(format!("no recording of {name}"));
        }
        faults.extend(waiting.iter().map(|file| format!("{name}/{file}: not written yet")));
        faults.extend(accepted.temporary());
    }
    assert!(faults.is_empty(), "\n{}\n", faults.join("\n"));
}

/// Every route that is written has a recording, or a sentence in `contract/untested.d/` that says why not.
/// Strict: those that are not written too, and no sentence may still say "until".
#[test]
fn every_route_has_a_recording_or_a_reason() {
    let recorded: Vec<String> = ["linux", "windows"]
        .iter()
        .flat_map(|system| recording::groups(&contract().join("recordings").join(system)))
        .flatten()
        .map(|recording| shape_of(&recording.route))
        .collect();
    let (routes, reasons) = (routes(), reasons());
    let mut faults = Vec::new();
    for Route { name, is_written } in &routes {
        let is_known = |known: &String| *known == shape_of(name);
        let has_reason = reasons.keys().map(|route| shape_of(route)).any(|route| is_known(&route));
        if (*is_written || is_strict()) && !recorded.iter().any(is_known) && !has_reason {
            faults.push(format!("{name}: no recording, and no reason in contract/untested.d/"));
        }
    }
    for (name, why) in &reasons {
        if !routes.iter().any(|route| shape_of(&route.name) == shape_of(name)) {
            faults
                .push(format!("{name}: in contract/untested.d/, but no such route (write it without /api)"));
        }
        if is_strict() && why.starts_with("until ") {
            faults.push(format!("{name}: {why}"));
        }
    }
    assert!(faults.is_empty(), "\n{}\n", faults.join("\n"));
}

/// `{"routes": {"GET /x": "why"}}` in each file of `untested.d/`.
fn reasons() -> BTreeMap<String, String> {
    let files = fs::read_dir(contract().join("untested.d")).into_iter().flatten().flatten();
    let mut reasons = BTreeMap::new();
    for file in files.map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|it| it == "json"))
    {
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let found: BTreeMap<String, String> =
            serde_json::from_value(json["routes"].clone()).unwrap_or_default();
        reasons.extend(found.into_iter().filter(|(_, why)| !why.is_empty()));
    }
    reasons
}

/// `GET /systems/{}`: the two sides do not give the parts of an address the same names.
fn shape_of(route: &str) -> String {
    regex::Regex::new(r"\{[^}]*\}").unwrap().replace_all(route, "{}").into_owned()
}

struct Route {
    /// As the recordings write it: `GET /systems/{system_id}`.
    name: String,
    is_written: bool,
}

/// Read from the source.
fn routes() -> Vec<Route> {
    let route = regex::Regex::new(r#"\.route\(\s*"([^"]+)",\s*((?:\w+\([^()]*\)\.?)+)"#).unwrap();
    let method = regex::Regex::new(r"(\w+)\(([^()]*)\)").unwrap();
    let mut found = Vec::new();
    for file in source_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let text = fs::read_to_string(&file).unwrap();
        for route in route.captures_iter(&text) {
            let path = route[1].strip_prefix("/api").unwrap_or(&route[1]);
            for method in method.captures_iter(&route[2]) {
                let verb =
                    if &method[1] == "any" { "WEBSOCKET".to_owned() } else { method[1].to_uppercase() };
                let is_written = !method[2].contains("not_ready");
                found.push(Route { name: format!("{verb} {path}"), is_written });
            }
        }
    }
    assert!(found.len() > 100, "the routes are not read any more");
    found
}

/// All but the routes of the fake PC, which no release has.
fn source_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            files.extend(source_files(&path));
        } else if path.file_name().is_some_and(|name| name != "dev.rs" && name != "tests.rs") {
            files.push(path);
        }
    }
    files
}
