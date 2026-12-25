//! A registry in memory, empty at the start, and installers that do what a test said. Spec 07 §5.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};

use super::controls::{Controls, lock};
use crate::{Hive, Installers, Result};

#[derive(Default)]
struct State {
    /// By hive, key, name.
    registry: BTreeMap<(String, String, String), String>,
    signer: Option<String>,
    /// The program the next installer puts there.
    makes: Option<PathBuf>,
}

pub struct FakeInstallers {
    controls: Arc<Controls>,
    /// Shared with the events that change it.
    state: Arc<Mutex<State>>,
}

impl FakeInstallers {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let state = Arc::<Mutex<State>>::default();
        let text = |body: &Value, key: &str| body[key].as_str().unwrap_or_default().to_owned();
        let told = state.clone();
        let example =
            json!({"hive": "User", "key": r"Software\Valve\Steam", "name": "SteamExe", "value": "x"});
        controls.on("registry", example, move |body| {
            let place = (text(body, "hive"), text(body, "key"), text(body, "name"));
            lock(&told).registry.insert(place, text(body, "value"));
            Ok(())
        });
        let told = state.clone();
        controls.on("installer", json!({"signer": "Valve Corp.", "makes": "/steam.exe"}), move |body| {
            let mut state = lock(&told);
            state.signer = body["signer"].as_str().map(str::to_owned);
            state.makes = body["makes"].as_str().map(PathBuf::from);
            Ok(())
        });
        Self { controls: controls.clone(), state }
    }
}

impl Installers for FakeInstallers {
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>> {
        self.controls.check("installers")?;
        let (hive, start) =
            (format!("{hive:?}"), if key.is_empty() { String::new() } else { format!(r"{key}\") });
        let state = lock(&self.state);
        let keys = state.registry.keys().filter(|(place, ..)| *place == hive);
        let mut names: Vec<String> = keys
            .filter_map(|(_, found, _)| found.strip_prefix(&start)?.split('\\').next().map(str::to_owned))
            .collect();
        names.dedup();
        Ok(names)
    }

    fn value(&self, hive: Hive, key: &str, name: &str) -> Option<String> {
        self.controls.check("installers").ok()?;
        lock(&self.state).registry.get(&(format!("{hive:?}"), key.to_owned(), name.to_owned())).cloned()
    }

    fn forget_value(&self, hive: Hive, key: &str, name: &str) -> Result<()> {
        self.controls.act("installers", format!("forget {key} {name}"))?;
        lock(&self.state).registry.remove(&(format!("{hive:?}"), key.to_owned(), name.to_owned()));
        Ok(())
    }

    fn forget_key(&self, hive: Hive, key: &str) -> Result<()> {
        self.controls.act("installers", format!("forget {key}"))?;
        let (hive, start) = (format!("{hive:?}"), format!(r"{key}\"));
        lock(&self.state)
            .registry
            .retain(|(place, found, _), _| *place != hive || !(found == key || found.starts_with(&start)));
        Ok(())
    }

    fn signer(&self, _program: &Path) -> Result<Option<String>> {
        self.controls.check("installers")?;
        Ok(lock(&self.state).signer.clone())
    }

    fn run(&self, installer: &Path, args: &[OsString], _limit: Duration) -> Result<i32> {
        let name = installer.file_name().unwrap_or_default().display();
        let words: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
        self.controls.act("installers", format!("run {name} {}", words.join(" ")))?;
        if let Some(program) = lock(&self.state).makes.take() {
            fs::create_dir_all(program.parent().unwrap_or(Path::new("")))?;
            fs::write(program, b"MZ")?;
        }
        Ok(0)
    }

    fn run_unseen(
        &self,
        program: &Path,
        args: &str,
        is_done: &mut dyn FnMut() -> bool,
        _limit: Duration,
    ) -> Result<bool> {
        let name = program.file_name().unwrap_or_default().display();
        self.controls.act("installers", format!("run unseen {name} {args}"))?;
        Ok(is_done())
    }
}
