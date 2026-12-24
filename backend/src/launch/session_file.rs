//! `config/session.json`: what lets a restarted server find the games again. Spec 05 §3.1.
//!
//! It exists only while a program runs. The Python editions read it after a downgrade and wrote it before an
//! update, so its names never change. Linux wrote the first row twice, at the top and in `sessions`.

use std::{
    ffi::OsString,
    fs, io,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use platform::{EnvChange, SavedTree, files};
use serde::Serialize;
use serde_json::{Value, json};

use super::{SessionState, sessions::now};
use crate::{
    App,
    foundation::{GameKey, RunId, SystemId, errors::Result, paths::Paths},
    packs::{LaunchPlan, PlanKind, PortScript},
};

const SETTINGS: &str = ":settings";
/// A disk that slept has to spin up first.
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub tree: SavedTree,
    #[serde(flatten)]
    game: GameKey,
    exec_path: String,
    rom_path: String,
    launch_args: Vec<String>,
    pub started_at: f64,
    pub state: SessionState,
    #[serde(rename = "bg_since")]
    pub suspended_at: f64,
    #[serde(rename = "bg_total")]
    pub suspended: f64,
    port: bool,
    /// The number placed saves are filed under: the game keeps it when the server starts again.
    #[serde(rename = "session")]
    run: RunId,
    /// Who started it. The Python editions do not write it.
    #[serde(rename = "profile", skip_serializing_if = "Option::is_none")]
    player: Option<String>,
}

impl Row {
    pub fn new(
        plan: &LaunchPlan,
        run: RunId,
        tree: SavedTree,
        started_at: f64,
        player: Option<String>,
    ) -> Self {
        Self {
            tree,
            game: plan.game.clone(),
            exec_path: plan.program.to_string_lossy().into_owned(),
            rom_path: plan.rom.as_ref().map(|rom| rom.to_string_lossy().into_owned()).unwrap_or_default(),
            launch_args: plan.args.iter().map(|word| word.to_string_lossy().into_owned()).collect(),
            started_at,
            state: SessionState::Foreground,
            suspended_at: 0.0,
            suspended: 0.0,
            port: plan.kind == PlanKind::Port,
            run,
            player,
        }
    }
}

/// Writes how things are now. Spec 05 §3.1.
pub async fn write(app: &App) -> Result<()> {
    let of_worker = app.clone();
    let written = app.workers.run("session file", LIMIT, move || {
        let sessions = &of_worker.launch.sessions;
        sessions.file.write(|| sessions.rows())
    });
    written.await.inspect_err(|error| log::error!("session.json was not written: {}", error.words()))
}

/// The same for a game the file names already, or that has ended: a failure costs what the next server knows of
/// it, never the game.
pub async fn save(app: &App) {
    let _ = write(app).await;
}

/// A row, read back. Its pack is looked for by the caller.
#[derive(Debug, Clone)]
pub struct Found {
    pub tree: SavedTree,
    pub plan: LaunchPlan,
    pub state: SessionState,
    pub started_at: f64,
    pub suspended_at: f64,
    pub suspended: f64,
    /// Absent in the files of the Python editions.
    pub run: Option<u64>,
    pub player: Option<String>,
}

pub struct SessionFile {
    path: PathBuf,
    /// Two writes never cross: the last one says how things are.
    writing: Mutex<()>,
}

impl SessionFile {
    pub fn new(paths: &Paths) -> Self {
        Self { path: paths.config_file("session.json"), writing: Mutex::default() }
    }

    /// `rows` is asked once it is this write's turn. Blocks.
    pub fn write(&self, rows: impl FnOnce() -> Vec<Row>) -> io::Result<()> {
        let _turn = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let rows = rows();
        let Some(first) = rows.first() else {
            return match fs::remove_file(&self.path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        };
        let mut file = json!(first);
        if let Some(fields) = file.as_object_mut() {
            fields.insert("sessions".to_owned(), json!(rows));
        }
        files::write_atomically(&self.path, &serde_json::to_vec_pretty(&file)?)
    }

    /// Both layouts. What cannot be read is no session, never an error: the start goes on. Blocks.
    pub fn read(&self) -> Vec<Found> {
        let bytes = match files::read_shared(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                log::warn!("session.json cannot be read: {error}");
                return Vec::new();
            }
        };
        let Ok(file) = serde_json::from_slice::<Value>(&bytes) else {
            log::warn!("session.json is damaged: no game is looked for");
            return Vec::new();
        };
        match file.get("sessions").and_then(Value::as_array) {
            Some(rows) => rows.iter().filter_map(read_row).collect(),
            None => read_row(&file).into_iter().collect(),
        }
    }
}

/// Field by field: one that is wrong must not lose the game, which is still on the screen.
fn read_row(row: &Value) -> Option<Found> {
    let text = |name: &str| row[name].as_str().unwrap_or_default().to_owned();
    let number = |name: &str| row[name].as_f64().filter(|number| *number > 0.0).unwrap_or(0.0);
    let system_id = SystemId::parse(row["system_id"].as_str()?)?;
    let game = GameKey { game_key: text("game_key"), system_id };
    let is_port = row["port"] == true;
    let kind = if is_port {
        PlanKind::Port
    } else if game.game_key == game.system_id.as_str() {
        PlanKind::App
    } else if game.game_key.ends_with(SETTINGS) {
        PlanKind::Settings
    } else {
        PlanKind::Game
    };
    let rom = Some(text("rom_path")).filter(|rom| !rom.is_empty()).map(PathBuf::from);
    let words = row["launch_args"].as_array().into_iter().flatten();
    let is_behind = row["state"] == "background";
    let suspended_at = if is_behind && number("bg_since") == 0.0 { now() } else { number("bg_since") };
    let started_at = number("started_at");
    let plan = LaunchPlan {
        label: game.system_id.to_string(),
        kind,
        pack: None,
        port: rom.clone().filter(|_| is_port).map(|path| PortScript {
            path,
            sha256: None,
            saves: Vec::new(),
        }),
        rom,
        program: text("exec_path").into(),
        args: words.filter_map(|word| word.as_str().map(OsString::from)).collect(),
        env: EnvChange::default(),
        folder: None,
        as_user: false,
        fullscreen: None,
        game,
    };
    Some(Found {
        tree: read_tree(row),
        plan,
        state: if is_behind { SessionState::Background } else { SessionState::Foreground },
        started_at: if started_at == 0.0 { now() } else { started_at },
        suspended_at,
        suspended: number("bg_total"),
        run: row["session"].as_u64(),
        player: row["profile"].as_str().map(str::to_owned),
    })
}

fn read_tree(row: &Value) -> SavedTree {
    // Older files hold a number where newer ones hold a text.
    let word = |name: &str| match &row[name] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    SavedTree {
        pgid: row["pgid"].as_i64().and_then(|number| i32::try_from(number).ok()),
        job: row["job"].as_str().map(str::to_owned),
        pid: row["pid"].as_u64().and_then(|number| u32::try_from(number).ok()),
        boot_id: word("boot_id"),
        leader_start: word("leader_start"),
    }
}

#[cfg(test)]
mod tests {
    use platform::roots::Roots;
    use tempfile::TempDir;

    use super::*;

    fn file_in(folder: &TempDir) -> SessionFile {
        std::fs::create_dir_all(folder.path().join("config")).unwrap();
        let here = folder.path().to_owned();
        SessionFile::new(&Paths::new(Roots {
            root: here.clone(),
            data: here.clone(),
            state: here.clone(),
            home: here,
        }))
    }

    fn read(text: &str) -> Vec<Found> {
        let folder = TempDir::new().unwrap();
        let file = file_in(&folder);
        std::fs::write(&file.path, text).unwrap();
        file.read()
    }

    /// Written by the code of the Linux edition in Python, with a game suspended under an application.
    const OF_LINUX: &str = include_str!("tests/session-linux.json");
    /// By that of the Windows edition in Python.
    const OF_WINDOWS: &str = include_str!("tests/session-windows.json");

    // spec 05 §3.1
    #[test]
    fn the_file_of_the_present_linux_edition_is_read() {
        let rows = read(OF_LINUX);
        assert_eq!(rows.len(), 2);
        let game = &rows[0];
        assert_eq!(game.tree.pgid, Some(48213));
        assert_eq!(game.tree.leader_start, "1934407");
        assert_eq!(game.plan.game.game_key, "Comet Run (USA).cue");
        assert_eq!((game.plan.kind, game.state), (PlanKind::Game, SessionState::Background));
        assert_eq!(game.plan.args.len(), 2);
        assert_eq!((game.suspended, game.run), (12.5, None));
        assert_eq!((rows[1].plan.kind, rows[1].state), (PlanKind::App, SessionState::Foreground));
        assert_eq!(rows[1].plan.rom, None);
    }

    // spec 05 §3.1
    #[test]
    fn the_file_of_the_present_windows_edition_is_read() {
        let rows = read(OF_WINDOWS);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].tree.job.as_deref(), Some(r"Local\GameCore-0123456789abcdef0123456789abcdef"));
        assert_eq!((rows[0].tree.pid, rows[0].tree.boot_id.as_str()), (Some(6120), "143"));
        assert_eq!(rows[0].plan.kind, PlanKind::Port);
        assert!(rows[0].plan.port.is_some());
        assert_eq!(rows[1].plan.kind, PlanKind::Game);
    }

    #[test]
    fn a_file_without_a_list_is_one_session() {
        let one =
            json!({"pgid": 7, "game_key": "a.nes", "system_id": "nes", "state": "odd", "bg_since": "x"});
        let rows = read(&one.to_string());
        assert_eq!((rows.len(), rows[0].state), (1, SessionState::Foreground));
        assert!(rows[0].started_at > 0.0);
    }

    // spec 05 R35
    #[test]
    fn a_stale_damaged_or_absent_file_is_normal() {
        let folder = TempDir::new().unwrap();
        assert!(file_in(&folder).read().is_empty());
        for text in
            ["", "{", "[]", "7", r#"{"sessions": 3}"#, r#"{"sessions": [1, {}, {"system_id": "../x"}]}"#]
        {
            assert!(read(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_row_comes_back_as_it_was_written_and_the_last_one_takes_the_file_away() {
        let folder = TempDir::new().unwrap();
        let file = file_in(&folder);
        let plan = read(OF_LINUX).remove(0).plan;
        let tree =
            SavedTree { pgid: Some(9), boot_id: "b".into(), leader_start: "1".into(), ..Default::default() };
        let row = Row {
            state: SessionState::Background,
            suspended_at: 1_700_000_100.0,
            suspended: 3.0,
            ..Row::new(&plan, RunId(4), tree.clone(), 1_700_000_000.0, None)
        };
        file.write(|| vec![row.clone(), row]).unwrap();
        let rows = file.read();
        assert_eq!((rows.len(), rows[0].run, &rows[0].tree), (2, Some(4), &tree));
        assert_eq!((rows[0].suspended_at, rows[0].suspended), (1_700_000_100.0, 3.0));
        // The Linux edition in Python also looks at the top.
        let text: Value = serde_json::from_slice(&std::fs::read(&file.path).unwrap()).unwrap();
        assert_eq!(text["pgid"], 9);
        file.write(Vec::new).unwrap();
        assert!(!file.path.exists());
        file.write(Vec::new).unwrap();
    }
}
