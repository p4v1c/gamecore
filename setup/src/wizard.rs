//! The questions of an install on the TV, answered with a pad. Spec 11 §1.9, §1.15.
//!
//! Pages served on this PC only, to whoever holds the address with its single-use token, and shown by the
//! shell of the release. The engine runs in this very program: no password nor key is ever in a file.

mod pc;
mod run;
mod server;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};

use crate::{
    lock::Lock,
    record::Record,
    settings::{Mode, Settings},
    system::{Said, SystemSetup},
    update::{fetch, plan},
};

/// Its folder in that of the record. An uninstall takes it away.
pub const FOLDER: &str = "wizard";
/// A page asks every second, but a browser slows down one that is not in front.
const SILENCE: Duration = Duration::from_secs(90);
/// What a stopped install may still take to end by itself.
const LAST_STEP: Duration = Duration::from_secs(20);

struct Wizard {
    system: Arc<dyn SystemSetup>,
    /// Holds the shell that shows the pages, and the list of emulators.
    shown: PathBuf,
    /// To install. `None`: the version already there is kept.
    release: Option<PathBuf>,
    /// Ours alone, for what is downloaded.
    work: PathBuf,
    /// This PC started into GameCore before.
    was_console: bool,
    run: Mutex<run::Run>,
    last_seen: Mutex<Instant>,
    was_seen: AtomicBool,
    is_leaving: AtomicBool,
    /// GameCore ran, and an install stopped it. Started at once, it would cover the last page.
    must_start: Arc<AtomicBool>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `release`: the unpacked one this program came in. Without it, that of the PC is shown when this is its own
/// program, else the newest one is downloaded: once, and only into a folder nobody else may write.
pub fn run(system: &Arc<dyn SystemSetup>, release: Option<PathBuf>) -> Result<()> {
    system.prepare_state_dir()?;
    let work = system.state_dir().join(FOLDER);
    std::fs::create_dir_all(&work)?;
    let _alone = Lock::take(&work)?;
    let installed = Settings::installed(&Record::open(&system.state_dir())?, &system.facts())?;
    let is_its_own = |settings: &Settings| {
        let Ok(ours) = std::env::current_exe() else { return false };
        let installed = settings.root.join(crate::release::program(system.facts().os, "gamecore-setup"));
        // By what is in it: on Linux root runs a copy, outside the folder of GameCore.
        matches!((std::fs::read(ours), std::fs::read(installed)), (Ok(a), Ok(b)) if a == b)
    };
    let (shown, release) = match release {
        Some(release) => (release.clone(), Some(release)),
        None if installed.as_ref().is_some_and(is_its_own) => {
            (installed.as_ref().map(|settings| settings.root.clone()).unwrap_or_default(), None)
        }
        None => {
            let say = |said| {
                if let Said::Line(text) | Said::Warning(text) = said {
                    println!("{text}");
                }
            };
            let tree = fetch::unpacked(&**system, fetch::LATEST, &work, &say)?;
            (tree.clone(), Some(tree))
        }
    };
    let wizard = Arc::new(Wizard::new(system.clone(), shown, release, work, installed.as_ref()));
    let ended = server::serve(&wizard);
    for left in ["release", "addons"] {
        // The shell may still run from it. The next wizard empties it first.
        let _ = plan::remove(&wizard.work.join(left));
    }
    ended
}

impl Wizard {
    fn new(
        system: Arc<dyn SystemSetup>,
        shown: PathBuf,
        release: Option<PathBuf>,
        work: PathBuf,
        installed: Option<&Settings>,
    ) -> Self {
        Self {
            system,
            shown,
            release,
            work,
            was_console: installed.is_some_and(|settings| settings.mode == Mode::Console),
            run: Mutex::default(),
            last_seen: Mutex::new(Instant::now()),
            was_seen: AtomicBool::new(false),
            is_leaving: AtomicBool::new(false),
            must_start: Arc::default(),
        }
    }

    /// At the end, however it came.
    fn start_what_was_stopped(&self) -> Result<()> {
        if !self.must_start.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.system.start_all(&fetch::installed(&*self.system)?.root).context("GameCore did not start again")
    }

    fn seen(&self) {
        *held(&self.last_seen) = Instant::now();
        self.was_seen.store(true, Ordering::SeqCst);
    }

    /// Comes back when somebody left the wizard, or its window is gone. An install that nobody watches any
    /// more goes on to its end; one that was left is stopped.
    async fn ended(&self) -> Result<()> {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if self.is_leaving.load(Ordering::SeqCst) {
                break;
            }
            if held(&self.run).is_running || held(&self.last_seen).elapsed() < SILENCE {
                continue;
            }
            if self.was_seen.load(Ordering::SeqCst) {
                return Ok(());
            }
            bail!(
                "the installer's window did not open. The same questions can be answered in a terminal: gamecore-setup install"
            );
        }
        if held(&self.run).is_running {
            self.system.stop_programs();
            let end = Instant::now() + LAST_STEP;
            while held(&self.run).is_running && Instant::now() < end {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
