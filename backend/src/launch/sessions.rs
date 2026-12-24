//! Which games there are, and who may change it. One owner: every change is one call here, made of one piece.
//!
//! Slow work is done by the callers, between two calls. It comes back with its `RunId`, and says nothing for a
//! run that has ended meanwhile.

use std::{
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use platform::{Cancel, Tree};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::{
    SessionKind, SessionRow, SessionState, SessionView,
    session_file::{self, Row, SessionFile},
};
use crate::{
    App,
    foundation::{Error, GameKey, RunId, errors::Result, paths::Paths},
    packs::{LaunchPlan, PlanKind},
};

/// A PC sold with 16 GB reports a little less than 16 GiB.
const MUCH_MEMORY: u64 = 15 << 30;

/// One started program. What changes about it is in its `Slot`.
pub struct Session {
    pub run: RunId,
    pub plan: LaunchPlan,
    pub tree: Arc<dyn Tree>,
    /// Seconds since 1970, as the file keeps it.
    pub started_at: f64,
    /// The profile that started it: an application stays open when another one takes over.
    pub player: Option<String>,
    /// Set when the session is over and its saves are back.
    pub over: CancellationToken,
    /// Ends the wait for its first window: it is over, or was suspended meanwhile.
    pub window_wait: Cancel,
}

struct Slot {
    session: Arc<Session>,
    state: SessionState,
    clock: PlayClock,
    /// Somebody asked for its end: it is not a crash, and nobody asks twice.
    is_closing: bool,
    /// Its processes are gone, and one task is putting everything back.
    is_ending: bool,
}

/// Seconds played. Those spent suspended do not count, whatever happens to the clock of the PC.
struct PlayClock {
    played: Duration,
    running_since: Option<Instant>,
    /// For the file only.
    suspended_at: f64,
    suspended: f64,
}

impl PlayClock {
    fn played(&self) -> Duration {
        self.played + self.running_since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    fn stop(&mut self) {
        self.played = self.played();
        self.running_since = None;
        self.suspended_at = now();
    }

    fn go_on(&mut self) {
        self.running_since.get_or_insert_with(Instant::now);
        if self.suspended_at > 0.0 {
            self.suspended += (now() - self.suspended_at).max(0.0);
        }
        self.suspended_at = 0.0;
    }
}

/// Seconds since 1970.
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64())
}

#[derive(Default)]
struct Board {
    last_run: u64,
    /// The sentence of a refusal, while launches are closed.
    gate: Option<String>,
    /// The launch between its refusals and its start.
    claimed: Option<GameKey>,
    /// Written in the file before the program is started, which is the only moment it matters.
    intent: Option<Row>,
    /// In the order they were started.
    slots: Vec<Slot>,
}

pub struct Sessions {
    board: Mutex<Board>,
    pub file: SessionFile,
    most: OnceLock<usize>,
    /// Held for the whole of a suspend or a resume, and while a launch takes its place.
    pub moves: tokio::sync::Mutex<()>,
    /// A claim was given back.
    pub settled: Notify,
    /// There is a program to watch.
    opened: Notify,
}

/// The right to start one program. Dropping it gives it back.
pub struct Claim {
    app: App,
    pub run: RunId,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let sessions = &self.app.launch.sessions;
        let mut board = sessions.board();
        board.claimed = None;
        board.intent = None;
        drop(board);
        sessions.settled.notify_waiters();
    }
}

impl Claim {
    /// This number is never given again: work of this launch that is late may still name it.
    pub fn burn_run(&self) {
        let mut board = self.app.launch.sessions.board();
        board.last_run = board.last_run.max(self.run.0);
    }

    pub fn write_intent(&self, row: Row) {
        self.app.launch.sessions.board().intent = Some(row);
    }

    /// The program runs: it has the screen.
    pub fn open(
        &self,
        plan: LaunchPlan,
        tree: Arc<dyn Tree>,
        started_at: f64,
        player: Option<String>,
    ) -> Arc<Session> {
        let session = Arc::new(Session {
            run: self.run,
            plan,
            tree,
            started_at,
            player,
            over: CancellationToken::new(),
            window_wait: Cancel::default(),
        });
        let sessions = &self.app.launch.sessions;
        let mut board = sessions.board();
        board.last_run = board.last_run.max(self.run.0);
        // In the same step, or a client would see neither the launch nor the game.
        board.intent = None;
        let clock = PlayClock {
            played: Duration::ZERO,
            running_since: Some(Instant::now()),
            suspended_at: 0.0,
            suspended: 0.0,
        };
        board.slots.push(Slot {
            session: session.clone(),
            state: SessionState::Foreground,
            clock,
            is_closing: false,
            is_ending: false,
        });
        sessions.opened.notify_one();
        session
    }
}

/// What the end of a session is told about it.
pub struct Ended {
    pub played: Duration,
    /// By GameCore, not by itself.
    pub was_closed: bool,
}

impl Sessions {
    pub fn new(paths: &Paths) -> Self {
        Self {
            board: Mutex::default(),
            file: SessionFile::new(paths),
            most: OnceLock::new(),
            moves: tokio::sync::Mutex::default(),
            settled: Notify::new(),
            opened: Notify::new(),
        }
    }

    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The test and the claim are one step: of two presses one is refused before anything is touched.
    pub fn claim(app: &App, game: &GameKey) -> Result<Claim> {
        let mut board = app.launch.sessions.board();
        board.check_free()?;
        if board.front().is_some() {
            return Err(Error::conflict("A game is already running"));
        }
        board.claimed = Some(game.clone());
        Ok(Claim { app: app.clone(), run: RunId(board.last_run + 1) })
    }

    pub fn check_free(&self) -> Result<()> {
        self.board().check_free()
    }

    pub fn is_claimed(&self) -> bool {
        self.board().claimed.is_some()
    }

    pub fn set_gate(&self, sentence: Option<&str>) {
        self.board().gate = sentence.map(str::to_owned);
    }

    /// Programs that may live at once. Counted from the memory of the PC, never from what is free now.
    /// Blocks the first time.
    pub fn most(&self, installed_memory: impl FnOnce() -> Option<u64>) -> usize {
        *self.most.get_or_init(|| {
            if installed_memory().is_some_and(|memory| memory >= MUCH_MEMORY) { 3 } else { 2 }
        })
    }

    /// Refuses one more program when `most` live already.
    pub fn check_room(&self, most: usize) -> Result<()> {
        let board = self.board();
        if board.slots.len() < most {
            return Ok(());
        }
        let names: Vec<_> = board.slots.iter().map(|slot| slot.session.plan.game.game_key.as_str()).collect();
        Err(Error::conflict(format!(
            "{} games and apps are already open ({}). Close one first.",
            names.len(),
            names.join(", ")
        )))
    }

    pub fn view(&self) -> SessionView {
        let board = self.board();
        let row = |slot: &Slot| slot.row();
        let is_behind = |slot: &&Slot| slot.state == SessionState::Background;
        SessionView {
            front: board.front().map(row),
            background: board.slots.iter().filter(is_behind).map(row).collect(),
        }
    }

    /// Whether a program has the screen, or is about to.
    pub fn is_screen_taken(&self) -> bool {
        let board = self.board();
        board.claimed.is_some() || board.front().is_some()
    }

    pub fn row(&self, run: RunId) -> Option<SessionRow> {
        self.board().slot(run).map(|slot| slot.row())
    }

    /// Ends at once when there is a program.
    pub async fn wait_for_one(&self) {
        while self.board().slots.is_empty() {
            self.opened.notified().await;
        }
    }

    pub fn all(&self) -> Vec<Arc<Session>> {
        self.board().slots.iter().map(|slot| slot.session.clone()).collect()
    }

    pub fn get(&self, run: RunId) -> Option<Arc<Session>> {
        self.board().slot(run).map(|slot| slot.session.clone())
    }

    /// The program on the screen, also while it is being closed: a second press must find it.
    pub fn front(&self) -> Option<Arc<Session>> {
        self.board().front().map(|slot| slot.session.clone())
    }

    pub fn is_front(&self, run: RunId) -> bool {
        self.board().front().is_some_and(|slot| slot.session.run == run)
    }

    pub fn state(&self, run: RunId) -> Option<SessionState> {
        self.board().slot(run).map(|slot| slot.state)
    }

    pub fn is_closing(&self, run: RunId) -> bool {
        self.board().slot(run).is_some_and(|slot| slot.is_closing || slot.is_ending)
    }

    /// Whether it is being closed, or has ended.
    pub fn is_over(&self, run: RunId) -> bool {
        self.board().slot(run).is_none_or(|slot| slot.is_closing || slot.is_ending)
    }

    /// Those suspended, the last one first.
    pub fn suspended(&self) -> Vec<Arc<Session>> {
        let board = self.board();
        let is_behind = |slot: &&Slot| slot.state == SessionState::Background && !slot.is_ending;
        let mut behind: Vec<_> = board.slots.iter().filter(is_behind).collect();
        behind.sort_by(|a, b| b.clock.suspended_at.total_cmp(&a.clock.suspended_at));
        behind.into_iter().map(|slot| slot.session.clone()).collect()
    }

    pub fn put_behind(&self, run: RunId) {
        if let Some(slot) = self.board().slot_mut(run) {
            slot.clock.stop();
            slot.state = SessionState::Background;
        }
    }

    pub fn put_in_front(&self, run: RunId) {
        if let Some(slot) = self.board().slot_mut(run) {
            slot.clock.go_on();
            slot.state = SessionState::Foreground;
        }
    }

    /// `false`: somebody is already closing it, or it is over.
    pub fn begin_close(&self, run: RunId) -> bool {
        self.board().slot_mut(run).is_some_and(|slot| !std::mem::replace(&mut slot.is_closing, true))
    }

    /// It would not end: the next one may try again.
    pub fn give_up_close(&self, run: RunId) {
        if let Some(slot) = self.board().slot_mut(run) {
            slot.is_closing = false;
        }
    }

    /// `None`: another task is ending it, or it is over.
    pub fn begin_end(&self, run: RunId) -> Option<Ended> {
        let mut board = self.board();
        let slot = board.slot_mut(run)?;
        if std::mem::replace(&mut slot.is_ending, true) {
            return None;
        }
        slot.clock.stop();
        Some(Ended { played: slot.clock.played(), was_closed: slot.is_closing })
    }

    pub fn remove(&self, run: RunId) {
        self.board().slots.retain(|slot| slot.session.run != run);
    }

    /// A program a former server left running. Gives its number: the one it had, unless it is taken.
    pub fn adopt(
        &self,
        found: session_file::Found,
        tree: Arc<dyn Tree>,
        state: SessionState,
    ) -> Arc<Session> {
        let mut board = self.board();
        let had = found.run.filter(|run| *run > 0 && board.slot(RunId(*run)).is_none());
        let run = RunId(had.unwrap_or(board.last_run + 1));
        board.last_run = board.last_run.max(run.0);
        let until = if state == SessionState::Background { found.suspended_at } else { now() };
        let played = (until - found.started_at - found.suspended).max(0.0);
        let session = Arc::new(Session {
            run,
            plan: found.plan,
            tree,
            started_at: found.started_at,
            player: found.player,
            over: CancellationToken::new(),
            window_wait: Cancel::default(),
        });
        let is_front = state == SessionState::Foreground;
        board.slots.push(Slot {
            session: session.clone(),
            state,
            clock: PlayClock {
                played: Duration::try_from_secs_f64(played).unwrap_or_default(),
                running_since: is_front.then(Instant::now),
                suspended_at: if is_front { 0.0 } else { found.suspended_at },
                suspended: found.suspended,
            },
            is_closing: false,
            is_ending: false,
        });
        self.opened.notify_one();
        session
    }

    /// What the file must hold now.
    pub fn rows(&self) -> Vec<Row> {
        let board = self.board();
        let row = |slot: &Slot| {
            let Session { run, plan, tree, started_at, player, .. } = &*slot.session;
            let mut row = Row::new(plan, *run, tree.saved(), *started_at, player.clone());
            row.state = slot.state;
            row.suspended_at = slot.clock.suspended_at;
            row.suspended = slot.clock.suspended;
            row
        };
        board.slots.iter().map(row).chain(board.intent.clone()).collect()
    }
}

impl Board {
    fn check_free(&self) -> Result<()> {
        if let Some(sentence) = &self.gate {
            return Err(Error::conflict(sentence));
        }
        match self.claimed {
            Some(_) => Err(Error::conflict("A game is still starting")),
            None => Ok(()),
        }
    }

    fn slot(&self, run: RunId) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.session.run == run)
    }

    fn slot_mut(&mut self, run: RunId) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|slot| slot.session.run == run)
    }

    fn front(&self) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.state == SessionState::Foreground)
    }
}

impl Slot {
    fn row(&self) -> SessionRow {
        let plan = &self.session.plan;
        SessionRow {
            game: plan.game.clone(),
            rom_path: plan.rom.as_ref().map(|rom| rom.to_string_lossy().into_owned()).unwrap_or_default(),
            session: self.session.run,
            state: self.state,
            kind: if plan.kind == PlanKind::App { SessionKind::App } else { SessionKind::Game },
        }
    }
}
