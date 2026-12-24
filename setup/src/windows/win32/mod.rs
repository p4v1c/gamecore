//! Every raw call to Windows of the installer and of the session, and nothing else of them: what decides is
//! above, in functions that a test can call.

pub mod accounts;
pub mod blank_window;
pub mod firewall;
pub mod processes;
pub mod registry;
pub mod rights;
pub mod screen;
pub mod service_host;
pub mod services;
pub mod shell;
pub mod signals;
pub mod tasks;
pub mod text;
pub mod token;
pub mod wmi;

use std::{
    cell::Cell,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
};

use windows::Win32::{
    Foundation::HANDLE,
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
};

/// The handle the system's calls take. It lives as long as `owned`.
fn raw(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

/// # Safety
/// `handle` was just given to us alone, and `CloseHandle` is what ends it.
unsafe fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: the caller's promise is the same.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// COM, once per thread and never ended: ending it under a live object is a crash.
fn ensure_com() {
    thread_local!(static IS_READY: Cell<bool> = const { Cell::new(false) });
    if !IS_READY.replace(true) {
        // SAFETY: no pointer is given. A thread already set up another way answers an error and can be used.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }
}
