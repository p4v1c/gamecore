//! The files of `contract/`: what the present server answered, and the differences that were decided.

use std::{collections::BTreeMap, fs, path::Path};

use serde::Deserialize;
use serde_json::Value;

/// `recordings/<system>/<nnnn>-<name>.json`. Values that change with each run are marks: `<DATE>`, `<DATA>`.
#[derive(Debug, Deserialize)]
pub struct Recording {
    /// `0301-audio`.
    #[serde(skip)]
    pub file: String,
    /// The requests of a group are sent in order to one server on one sandbox.
    #[serde(default)]
    pub group: Option<String>,
    /// `GET /systems/{system_id}`.
    #[serde(default)]
    pub route: String,
    /// `shape`: only keys and types are the same at each run.
    #[serde(default)]
    pub compare: Option<String>,
    /// Name of a later `{name}`, and the field of the body it takes, or `cookie`.
    #[serde(default)]
    pub save: BTreeMap<String, String>,
    #[serde(default)]
    pub prepare: Vec<Preparation>,
    /// The only pads of the PC in this group, by the names of `fake-pc.json`. `None`: all of them.
    #[serde(default)]
    pub pads: Option<Vec<String>>,
    pub request: Request,
    pub status: u16,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body: Value,
    #[serde(default)]
    pub events: Vec<Value>,
    /// Files the request changed. `null`: deleted. `~/`: in the account's own folder.
    #[serde(default)]
    pub files: BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize)]
pub struct Request {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Value,
    #[serde(default)]
    pub upload: Option<Upload>,
}

#[derive(Debug, Deserialize)]
pub struct Upload {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub field: Option<String>,
}

/// Done to the player's folder before the start.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Preparation {
    Remove { remove: String },
    Copy { copy: String, to: String },
    Write { write: String, text: String },
}

impl Recording {
    pub fn only_reads(&self) -> bool {
        ["GET", "HEAD", "WEBSOCKET"].contains(&self.request.method.as_str())
    }
}

/// In the order of their names, one list per group.
pub fn groups(folder: &Path) -> Vec<Vec<Recording>> {
    let mut files: Vec<_> =
        fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()).collect();
    files.retain(|path| path.extension().is_some_and(|suffix| suffix == "json"));
    files.sort();
    let mut groups: Vec<Vec<Recording>> = Vec::new();
    for path in files {
        // The game of the recordings is a script that Python runs. Here the program plays it.
        let text =
            fs::read_to_string(&path).unwrap().replace("<CONTRACT>/python/fake_game.py", "<GAME_ARGS>");
        let mut recording: Recording =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        recording.file = path.file_stem().unwrap().to_string_lossy().into_owned();
        match groups.last_mut() {
            Some(group) if recording.group.is_some() && group[0].group == recording.group => {
                group.push(recording);
            }
            _ => groups.push(vec![recording]),
        }
    }
    groups
}

/// One entry of `differences.d/<package>.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Difference {
    /// `linux/0301-audio`.
    recording: String,
    /// Where: `status`, `headers.allow`, `body.ip`, `events`, `files.config/theme.json`.
    at: Vec<String>,
    /// One sentence.
    why: String,
    /// The rule that asks for it: `01 §2.1`.
    spec: String,
    /// The package that will end it. It may then come and go until everything is merged.
    #[serde(default)]
    until: Option<String>,
}

/// `added.json`: by route, or `*` for all of them, what is new and why. A place that ends with `*` is every one
/// that starts so. `{"GET /systems": {"body[].gameCount":
/// "the home page needs it"}}`.
pub struct Added(BTreeMap<String, BTreeMap<String, String>>);

impl Added {
    pub fn read(contract: &Path) -> Self {
        let text = fs::read(contract.join("added.json")).unwrap();
        let routes: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_slice(&text).unwrap();
        for (route, places) in &routes {
            for (place, why) in places {
                assert!(!why.is_empty(), "added.json: {route} {place} says no reason");
            }
        }
        Self(routes)
    }

    pub fn is_wanted(&self, route: &str, place: &str) -> bool {
        let names_it =
            |known: &String| known.strip_suffix('*').map_or(known == place, |start| place.starts_with(start));
        [route, "*"].iter().any(|route| self.0.get(*route).is_some_and(|known| known.keys().any(names_it)))
    }
}

pub struct Accepted {
    system: String,
    entries: Vec<Difference>,
}

impl Accepted {
    pub fn read(folder: &Path, system: &str) -> Self {
        let mut entries = Vec::new();
        for path in fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()) {
            if path.extension().is_none_or(|suffix| suffix != "json") {
                continue;
            }
            let found: Vec<Difference> = serde_json::from_slice(&fs::read(&path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            for entry in &found {
                let is_explained = !entry.why.is_empty() && !entry.spec.is_empty();
                assert!(is_explained, "{}: {} says no reason", path.display(), entry.recording);
            }
            entries.extend(found);
        }
        entries.retain(|entry| entry.recording.starts_with(&format!("{system}/")));
        Self { system: system.to_owned(), entries }
    }

    /// `found`: where the answer differs, and how. `Ok(true)`: exactly as listed.
    pub fn judge(&mut self, file: &str, found: &[(String, String)]) -> Result<bool, String> {
        let name = format!("{}/{file}", self.system);
        let listed: Vec<_> = self.entries.iter().filter(|entry| entry.recording == name).collect();
        let is_listed = |place: &str| listed.iter().any(|entry| entry.at.iter().any(|at| at == place));
        let mut faults: Vec<String> = found
            .iter()
            .filter(|(place, _)| !is_listed(place))
            .map(|(place, how)| format!("{name}: {place}: {how}"))
            .collect();
        for entry in listed.iter().filter(|entry| entry.until.is_none()) {
            for at in entry.at.iter().filter(|at| !found.iter().any(|(place, _)| place == *at)) {
                faults.push(format!("{name}: {at} is listed as a difference and does not differ any more"));
            }
        }
        if faults.is_empty() { Ok(!found.is_empty()) } else { Err(faults.join("\n")) }
    }

    /// Entries that wait for a package: none may be left at the end.
    pub fn temporary(&self) -> Vec<String> {
        let waiting = self.entries.iter().filter_map(|entry| Some((entry, entry.until.as_ref()?)));
        waiting.map(|(entry, until)| format!("{}: still waits for {until}", entry.recording)).collect()
    }
}
