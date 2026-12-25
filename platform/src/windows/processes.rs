//! Windows: a game's whole process tree as one job.
//!
//! The first process is born suspended, joins the job, then runs: everything it starts is born inside, so that
//! freezing and ending reach the whole tree. The job has no "kill on close": a server that restarts closes its
//! handles, and its games go on.

mod call;
mod command;
mod inspect;
mod job;
mod start;
mod unelevated;

use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Read},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, OwnedHandle},
    },
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use sha2::{Digest, Sha256};
use windows::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE,
    },
    Storage::FileSystem::FILE_SHARE_READ,
    System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
};

pub(super) use inspect::{
    command_line, created, every_entry, every_process, image_name, image_path, open as open_process,
    own_session,
};
pub(super) use job::Job;

use super::game_windows;
use crate::{CloseHint, Error, Launch, Processes, Result, SESSION_VARIABLE, SavedTree, SpawnError, Tree};
use inspect::{boot_id, start_time};

#[derive(Default)]
pub struct WindowsProcesses;

impl Processes for WindowsProcesses {
    fn spawn(&self, launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError> {
        let session = launch.env.set.iter().find(|(name, _)| name == SESSION_VARIABLE);
        let name = session.map(|(_, name)| name.to_string_lossy().into_owned());
        let name = name.ok_or_else(|| SpawnError::Other(format!("no {SESSION_VARIABLE} was given")))?;
        let script = match &launch.held_script {
            Some(expected) => Some(hold(&launch.program, expected)?),
            None => None,
        };
        let job = Job::create(&name).map_err(refused)?;
        let leader = start::start(&launch, &job, script.as_ref())?;
        if launch.is_call
            && let Some(job) = Job::open(&name)
        {
            call::keep_ahead(job);
        }
        Ok(Box::new(WindowsTree::new(job, name, leader)))
    }

    /// The name alone tells the job from every other: 128 random bits, gone with the boot. The pid and its
    /// date are for the Python edition, after a downgrade.
    fn reopen(&self, saved: &SavedTree, _command: &[OsString]) -> Option<Box<dyn Tree>> {
        let name = saved.job.as_ref()?;
        let job = Job::open(name)?;
        let pids = job.process_ids();
        let leader = saved.pid.filter(|pid| pids.contains(pid)).or_else(|| pids.first().copied())?;
        let tree = WindowsTree::new(job, name.clone(), leader);
        // The former server may have been cut before the first process had the handle that keeps the name.
        let _ = tree.job.hand_to(leader);
        Some(Box::new(tree))
    }

    fn installed_memory(&self) -> Option<u64> {
        let mut memory =
            MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..MEMORYSTATUSEX::default() };
        // SAFETY: the structure says its size.
        unsafe { GlobalMemoryStatusEx(&raw mut memory) }.ok()?;
        Some(memory.ullTotalPhys)
    }
}

fn refused(error: windows::core::Error) -> SpawnError {
    let is = |code: windows::Win32::Foundation::WIN32_ERROR| error.code() == code.to_hresult();
    if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
        SpawnError::NotFound
    } else if is(ERROR_ELEVATION_REQUIRED) {
        SpawnError::NeedsElevation
    } else if is(ERROR_ACCESS_DENIED) {
        SpawnError::NotExecutable
    } else {
        SpawnError::Other(error.message())
    }
}

/// Opens the script so that nobody can write, replace or rename it, then reads what will run.
fn hold(script: &Path, expected: &[u8; 32]) -> std::result::Result<OwnedHandle, SpawnError> {
    let read = || -> io::Result<(File, Vec<u8>)> {
        let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(script)?;
        let mut text = Vec::new();
        file.read_to_end(&mut text)?;
        Ok((file, text))
    };
    let (file, text) = read().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => SpawnError::NotFound,
        _ => SpawnError::Other(error.to_string()),
    })?;
    if Sha256::digest(&text).as_slice() == expected {
        Ok(file.into())
    } else {
        Err(SpawnError::ScriptChanged)
    }
}

struct Leader {
    pid: u32,
    start: String,
}

struct WindowsTree {
    job: Job,
    name: String,
    leader: Mutex<Leader>,
}

impl WindowsTree {
    fn new(job: Job, name: String, pid: u32) -> Self {
        Self { job, name, leader: Mutex::new(Leader { pid, start: start_time(pid) }) }
    }

    fn leader(&self) -> MutexGuard<'_, Leader> {
        self.leader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The name of a job dies with its last handle, which its first process holds for us. A launcher that
    /// starts the game and leaves passes it on.
    fn keep_a_leader(&self) {
        let pids = self.job.process_ids();
        let mut leader = self.leader();
        if pids.is_empty() || pids.contains(&leader.pid) {
            return;
        }
        if let Some(pid) = pids.into_iter().find(|pid| self.job.hand_to(*pid).is_ok()) {
            *leader = Leader { pid, start: start_time(pid) };
        }
    }
}

impl Tree for WindowsTree {
    /// As `is_alive` saw it last.
    fn saved(&self) -> SavedTree {
        let leader = self.leader();
        SavedTree {
            pgid: None,
            job: Some(self.name.clone()),
            pid: Some(leader.pid),
            boot_id: boot_id(),
            leader_start: leader.start.clone(),
        }
    }

    fn is_alive(&self) -> Result<bool> {
        let is_alive = self.job.living()? > 0;
        if is_alive {
            self.keep_a_leader();
        }
        Ok(is_alive)
    }

    fn suspend(&self) -> Result<()> {
        self.job.suspend()
    }

    fn resume(&self) -> Result<()> {
        self.job.resume()
    }

    /// Frozen ones too, and never asked: most emulators answer with a box no pad can press.
    fn terminate(&self) -> Result<()> {
        self.job.terminate()
    }

    /// Windows has no signal: both ways close its windows.
    fn ask_to_close(&self, _how: CloseHint) -> Result<bool> {
        game_windows::ask_to_close(&self.process_ids())
    }

    fn process_ids(&self) -> Vec<u32> {
        self.job.process_ids()
    }
}

/// The handle the system's calls take. It lives as long as `owned`.
pub(super) fn raw(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

fn failed(error: windows::core::Error) -> Error {
    Error::other(error)
}
