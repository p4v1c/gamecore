//! The voices of a call behind a busy game.
//!
//! Windows gives the threads that play a sound real time. Those of Chromium that receive and decode it are like
//! any other, and wait their turn behind a game that fills the processor. The whole process is not raised: the
//! pictures of a shared screen would then take the processor from the game.

use std::{
    collections::HashSet,
    os::windows::io::{FromRawHandle, OwnedHandle},
    thread,
    time::Duration,
};

use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        Threading::{
            GetThreadDescription, OpenThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
            THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
        },
    },
};

use super::{job::Job, raw};

/// Chromium's own names: the network of WebRTC, the messages between its processes, and the pool that codes and
/// decodes the voices. Behind a full processor (GameCore-Dev, 20 s): 11.6 s of the voices were lost, and none
/// with these raised; the friend lost 9.4 s, and none. The game kept its processor time.
const THREADS: [&str; 3] = ["WebRTC_W_and_N", "Chrome_ChildIOThread", "ThreadPoolForegroundWorker"];
/// They come with the call, not with the window.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Until the last process of the job ends.
pub fn keep_ahead(job: Job) {
    let watch = move || {
        while job.living().is_ok_and(|living| living > 0) {
            raise(&job.process_ids().into_iter().collect());
            thread::sleep(LOOK_EVERY);
        }
    };
    if let Err(error) = thread::Builder::new().name("call".into()).spawn(watch) {
        log::warn!("the call is not put before the games: {error}");
    }
}

fn raise(pids: &HashSet<u32>) {
    // One that ends meanwhile, or that Windows refuses, costs nothing but its own turn.
    for thread in threads_of(pids).unwrap_or_default() {
        // SAFETY: a plain call; a wrong number is an error.
        let opened = unsafe {
            OpenThread(THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION, false, thread)
        };
        let Ok(handle) = opened else { continue };
        // SAFETY: the handle was just opened, and nobody else closes it.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        if name_of(&handle).is_some_and(|name| THREADS.contains(&name.as_str())) {
            // SAFETY: the handle is open with the right to do it.
            let _ = unsafe { SetThreadPriority(raw(&handle), THREAD_PRIORITY_HIGHEST) };
        }
    }
}

fn name_of(thread: &OwnedHandle) -> Option<String> {
    // SAFETY: the handle is open with the right to ask.
    let text = unsafe { GetThreadDescription(raw(thread)) }.ok()?;
    // SAFETY: Windows ends the text with a zero.
    let name = unsafe { text.to_string() }.ok();
    // SAFETY: the text is ours to free, and is not used any more.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    name
}

fn threads_of(pids: &HashSet<u32>) -> windows::core::Result<Vec<u32>> {
    // SAFETY: a plain call, for every process.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }?;
    // SAFETY: the handle was just made, and nobody else closes it.
    let list = unsafe { OwnedHandle::from_raw_handle(list.0) };
    let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..THREADENTRY32::default() };
    let mut found = Vec::new();
    // SAFETY: `entry` says its size.
    let mut next = unsafe { Thread32First(raw(&list), &raw mut entry) };
    while next.is_ok() {
        if pids.contains(&entry.th32OwnerProcessID) {
            found.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        next = unsafe { Thread32Next(raw(&list), &raw mut entry) };
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_NORMAL};

    use super::*;

    /// The standard library gives Windows the name of each thread.
    fn priority_once_raised(name: &str) -> i32 {
        let (raised, wait) = std::sync::mpsc::channel::<()>();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            let _ = wait.recv();
            // SAFETY: gives a constant, nothing to close.
            let this = unsafe { GetCurrentThread() };
            // SAFETY: that constant is this thread.
            unsafe { GetThreadPriority(this) }
        });
        let thread = thread.unwrap();
        thread::sleep(Duration::from_millis(50));
        raise(&HashSet::from([std::process::id()]));
        raised.send(()).unwrap();
        thread.join().unwrap()
    }

    #[test]
    fn only_the_threads_of_the_voice_go_first() {
        assert_eq!(priority_once_raised(THREADS[0]), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(priority_once_raised("VideoEncoder"), THREAD_PRIORITY_NORMAL.0);
    }
}
