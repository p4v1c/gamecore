//! Programs that run in memory only. `POST /api/dev/game-ends` ends them all, as if the player had left the game;
//! `/api/dev/game-refuses-to-close {"refuses": true}` makes them ignore a polite request.

use std::{
    ffi::OsString,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use super::controls::{Controls, lock};
use crate::{CloseHint, Error, Launch, Processes, Result, SavedTree, SpawnError, Tree};

#[derive(Default)]
struct State {
    is_alive: AtomicBool,
    is_frozen: AtomicBool,
}

/// Process id and state of every program started so far.
type Trees = Arc<Mutex<Vec<(u32, Arc<State>)>>>;

struct FakeTree {
    controls: Arc<Controls>,
    refuses: Arc<AtomicBool>,
    pid: u32,
    state: Arc<State>,
}

pub struct FakeProcesses {
    controls: Arc<Controls>,
    refuses: Arc<AtomicBool>,
    trees: Trees,
    last_pid: AtomicU32,
}

impl FakeProcesses {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let trees: Trees = Arc::default();
        let ended = trees.clone();
        controls.on("game-ends", serde_json::Value::Null, move |_| {
            for (_, state) in lock(&ended).iter() {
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
        Self { controls: controls.clone(), refuses, trees, last_pid: AtomicU32::new(1000) }
    }

    fn tree(&self, pid: u32, state: Arc<State>) -> Box<dyn Tree> {
        Box::new(FakeTree { controls: self.controls.clone(), refuses: self.refuses.clone(), pid, state })
    }
}

impl Processes for FakeProcesses {
    fn spawn(&self, launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError> {
        let program = launch.program.file_name().unwrap_or_default().to_string_lossy();
        self.controls.act("processes", format!("spawn {program}")).map_err(|_| SpawnError::NotFound)?;
        let pid = self.last_pid.fetch_add(1, Ordering::SeqCst) + 1;
        let state = Arc::new(State { is_alive: AtomicBool::new(true), is_frozen: AtomicBool::new(false) });
        lock(&self.trees).push((pid, state.clone()));
        Ok(self.tree(pid, state))
    }

    /// Only within one run of the server: the programs are in its memory.
    fn reopen(&self, saved: &SavedTree, _command: &[OsString]) -> Option<Box<dyn Tree>> {
        let trees = lock(&self.trees);
        let (pid, state) = trees.iter().find(|(pid, _)| Some(*pid) == saved.pid)?;
        state.is_alive.load(Ordering::SeqCst).then(|| self.tree(*pid, state.clone()))
    }

    fn installed_memory(&self) -> Option<u64> {
        Some(8 << 30)
    }
}

impl Tree for FakeTree {
    fn saved(&self) -> SavedTree {
        SavedTree {
            pid: Some(self.pid),
            boot_id: "fake-boot".to_owned(),
            leader_start: self.pid.to_string(),
            ..SavedTree::default()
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
        vec![self.pid]
    }
}
