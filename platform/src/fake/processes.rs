//! Programs that run in memory only. `POST /api/dev/game-ends` ends them all, as if the player had left the
//! game; `/api/dev/game-refuses-to-close {"refuses": true}` makes them ignore a polite request.
//! `/api/dev/resume-refuses {"times": 1}`: the next one to be thawed stays frozen.
//!
//! With `GAMECORE_FAKE_GAME` in the environment, of the server or of the game, they are real processes of this
//! system instead: `gamecore fake-game`, which has no window. They outlive a server that is cut.

use std::{
    ffi::OsString,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};

use super::controls::{Controls, lock};
use crate::{CloseHint, Error, Launch, Os, Processes, Result, SESSION_VARIABLE, SavedTree, SpawnError, Tree};

const REAL: &str = "GAMECORE_FAKE_GAME";

#[derive(Default)]
struct State {
    pid: u32,
    /// The session's name.
    job: Option<String>,
    is_alive: AtomicBool,
    is_frozen: AtomicBool,
}

/// Every program started so far.
type Trees = Arc<Mutex<Vec<Arc<State>>>>;

struct FakeTree {
    controls: Arc<Controls>,
    refuses: Arc<AtomicBool>,
    /// How many of the next resumes fail.
    stays_frozen: Arc<AtomicU64>,
    state: Arc<State>,
}

pub struct FakeProcesses {
    controls: Arc<Controls>,
    refuses: Arc<AtomicBool>,
    /// How many of the next resumes fail.
    stays_frozen: Arc<AtomicU64>,
    trees: Trees,
    last_pid: AtomicU32,
    real: Arc<dyn Processes>,
}

impl FakeProcesses {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let trees: Trees = Arc::default();
        let ended = trees.clone();
        controls.on("game-ends", serde_json::Value::Null, move |_| {
            for state in lock(&ended).iter() {
                state.is_alive.store(false, Ordering::SeqCst);
            }
            Ok(())
        });
        let refuses = Arc::new(AtomicBool::new(false));
        let asked = refuses.clone();
        controls.on("game-refuses-to-close", serde_json::json!({"refuses": true}), move |body| {
            asked.store(body["refuses"] != false, Ordering::SeqCst);
            Ok(())
        });
        let stays_frozen = Arc::new(AtomicU64::new(0));
        let times = stays_frozen.clone();
        controls.on("resume-refuses", serde_json::json!({"times": 1}), move |body| {
            times.store(body["times"].as_u64().unwrap_or(1), Ordering::SeqCst);
            Ok(())
        });
        let real = crate::real().processes;
        Self {
            controls: controls.clone(),
            refuses,
            stays_frozen,
            trees,
            last_pid: AtomicU32::new(1000),
            real,
        }
    }

    fn tree(&self, state: Arc<State>) -> Box<dyn Tree> {
        Box::new(FakeTree {
            controls: self.controls.clone(),
            refuses: self.refuses.clone(),
            stays_frozen: self.stays_frozen.clone(),
            state,
        })
    }
}

impl Processes for FakeProcesses {
    fn spawn(&self, launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError> {
        let program = launch.program.file_name().unwrap_or_default().to_string_lossy();
        self.controls.act("processes", format!("spawn {program}")).map_err(|_| SpawnError::NotFound)?;
        let variable = |wanted: &str| launch.env.set.iter().find(|(name, _)| name == wanted);
        if variable(REAL).is_some() || std::env::var_os(REAL).is_some() {
            return self.real.spawn(launch);
        }
        // A grid names programs that are not on this PC. Those that say so by their path are missing.
        if launch.program.starts_with("/nowhere") {
            return Err(SpawnError::NotFound);
        }
        let state = Arc::new(State {
            pid: self.last_pid.fetch_add(1, Ordering::SeqCst) + 1,
            job: variable(SESSION_VARIABLE).map(|(_, name)| name.to_string_lossy().into_owned()),
            is_alive: AtomicBool::new(true),
            is_frozen: AtomicBool::new(false),
        });
        lock(&self.trees).push(state.clone());
        Ok(self.tree(state))
    }

    /// Those in memory only within one run of the server.
    fn reopen(&self, saved: &SavedTree, command: &[OsString]) -> Option<Box<dyn Tree>> {
        let trees = lock(&self.trees);
        let found = trees.iter().find(|state| saved.job.is_some() && state.job == saved.job);
        match found {
            Some(state) => state.is_alive.load(Ordering::SeqCst).then(|| self.tree(state.clone())),
            None if std::env::var_os(REAL).is_some() => self.real.reopen(saved, command),
            None => None,
        }
    }

    fn installed_memory(&self) -> Option<u64> {
        Some(8 << 30)
    }
}

impl Tree for FakeTree {
    fn saved(&self) -> SavedTree {
        let is_linux = self.controls.system == Os::Linux;
        SavedTree {
            pgid: is_linux.then(|| self.state.pid.cast_signed()),
            pid: (!is_linux).then_some(self.state.pid),
            job: self.state.job.clone(),
            boot_id: "fake-boot".to_owned(),
            leader_start: self.state.pid.to_string(),
        }
    }

    fn is_alive(&self) -> Result<bool> {
        self.controls.check("tree")?;
        Ok(self.state.is_alive.load(Ordering::SeqCst))
    }

    fn suspend(&self) -> Result<()> {
        self.controls.act("tree", "suspend")?;
        self.state.is_frozen.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn resume(&self) -> Result<()> {
        self.controls.act("tree", "resume")?;
        let refuses = |left: u64| left.checked_sub(1);
        if self.stays_frozen.try_update(Ordering::SeqCst, Ordering::SeqCst, refuses).is_ok() {
            return Err(Error::other("the fake PC refuses this resume"));
        }
        self.state.is_frozen.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn terminate(&self) -> Result<()> {
        self.controls.act("tree", "terminate")?;
        self.state.is_alive.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn ask_to_close(&self, how: CloseHint) -> Result<bool> {
        self.controls.act("tree", format!("ask to close by {how:?}"))?;
        if self.state.is_frozen.load(Ordering::SeqCst) && how == CloseHint::EndSignal {
            return Err(Error::other("a frozen process cannot obey"));
        }
        if !self.refuses.load(Ordering::SeqCst) {
            self.state.is_alive.store(false, Ordering::SeqCst);
        }
        Ok(true)
    }

    fn process_ids(&self) -> Vec<u32> {
        vec![self.state.pid]
    }
}
