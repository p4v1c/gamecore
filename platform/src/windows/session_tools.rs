//! Windows: a game is a job. What was running before joins it by the name every program of a game has in its
//! environment.

use std::{env, path::Path, thread};

use windows::{
    Win32::{
        System::{
            Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx},
            Threading::{PROCESS_SET_QUOTA, PROCESS_TERMINATE, TerminateProcess},
        },
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR},
};

use super::processes::{Job, created, every_entry, image_path, open_process, raw};
use crate::{Error, PadMirror, Result, Running, SESSION_VARIABLE, SessionTools};

/// What a program we end exits with.
const ENDED: u32 = 1;

#[derive(Default)]
pub struct WindowsSessionTools;

fn own_job() -> Option<Job> {
    Job::open(&env::var(SESSION_VARIABLE).ok()?)
}

impl SessionTools for WindowsSessionTools {
    fn every_process(&self) -> Vec<Running> {
        let entries = every_entry().into_iter();
        let running = entries.map(|entry| Running {
            pid: entry.pid,
            parent: entry.parent,
            born: created(entry.pid).unwrap_or_default(),
            path: image_path(entry.pid).into(),
            name: entry.name,
            args: Vec::new(),
        });
        running.collect()
    }

    fn own_processes(&self) -> Vec<Running> {
        let pids = own_job().map(|job| job.process_ids()).unwrap_or_default();
        let running = pids.into_iter().map(|pid| {
            let path = image_path(pid);
            let name = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
            Running { pid, name, path: path.into(), ..Running::default() }
        });
        running.collect()
    }

    fn adopt(&self, pids: &[u32]) -> Vec<u32> {
        let Some(job) = own_job() else { return Vec::new() };
        let joins = |pid: &u32| {
            open_process(*pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE)
                .and_then(|process| job.take(&process))
                .is_ok()
        };
        pids.iter().copied().filter(joins).collect()
    }

    fn end(&self, pid: u32) {
        if let Ok(process) = open_process(pid, PROCESS_TERMINATE) {
            // SAFETY: the handle is open with the right this needs.
            let _ = unsafe { TerminateProcess(raw(&process), ENDED) };
        }
    }

    /// On a thread of its own: a client may answer through an object that wants this kind of thread.
    fn open(&self, target: &Path) -> Result<()> {
        let target = HSTRING::from(target.as_os_str());
        let opened = thread::spawn(move || {
            // SAFETY: no pointer is given, and the thread is new.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            let mut asked = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpFile: PCWSTR(target.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..SHELLEXECUTEINFOW::default()
            };
            // SAFETY: the size is its own, and the text ends with a zero and outlives the call.
            unsafe { ShellExecuteExW(&raw mut asked) }
        });
        opened.join().map_err(|_| Error::other("Windows did not open it"))?.map_err(Error::other)
    }

    /// Windows and Steam give every pad to a game themselves.
    fn mirror_pads(&self) -> Result<Option<PadMirror>> {
        Ok(None)
    }
}
