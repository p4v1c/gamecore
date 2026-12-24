//! COM, set up once per thread and never ended: ending it while an object of another call still lives on
//! that thread is a crash.

use std::cell::Cell;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// Call it before any other COM function.
pub fn ensure() {
    thread_local!(static IS_READY: Cell<bool> = const { Cell::new(false) });
    if !IS_READY.replace(true) {
        // SAFETY: no pointer is given. A thread already set up another way answers an error and can be used.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }
}
