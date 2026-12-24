//! This program as a service of Windows.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicPtr, Ordering},
};

use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR},
        System::{
            RemoteDesktop::WTSGetActiveConsoleSessionId,
            Services::{
                RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_STOP,
                SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE, SERVICE_CONTROL_STOP,
                SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
                SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
                StartServiceCtrlDispatcherW,
            },
        },
        UI::WindowsAndMessaging::WTS_CONSOLE_CONNECT,
    },
    core::{HSTRING, PWSTR},
};

use super::text::wide;

pub trait Service: Send {
    /// Once started, and each time another sign-in takes the screen.
    fn on_screen_taken(&mut self);
    fn on_stop(&mut self);
}

static SERVICE: Mutex<Option<(String, Box<dyn Service>)>> = Mutex::new(None);
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

fn with_service(what: impl FnOnce(&mut dyn Service)) {
    if let Some((_, service)) = SERVICE.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        what(&mut **service);
    }
}

/// Comes back when Windows has stopped the service. An error when it was not Windows that started this program.
pub fn run(name: &str, service: Box<dyn Service>) -> Result<()> {
    *SERVICE.lock().unwrap_or_else(PoisonError::into_inner) = Some((name.to_owned(), service));
    let mut name = wide(name);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(begin) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the list ends with an empty line, and lives as long as the call, which is until the end.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }?;
    Ok(())
}

/// # Safety
/// Called by Windows, once.
unsafe extern "system" fn begin(_count: u32, _arguments: *mut PWSTR) {
    let name = {
        let service = SERVICE.lock().unwrap_or_else(PoisonError::into_inner);
        service.as_ref().map(|(name, _)| HSTRING::from(name.as_str())).unwrap_or_default()
    };
    // SAFETY: the name ends with a zero, and `on_control` is a function of this program.
    let Ok(status) = (unsafe { RegisterServiceCtrlHandlerExW(&name, Some(on_control), None) }) else {
        return;
    };
    STATUS.store(status.0, Ordering::SeqCst);
    say(SERVICE_RUNNING);
    with_service(|service| service.on_screen_taken());
}

/// # Safety
/// Called by Windows with the control it names.
unsafe extern "system" fn on_control(
    control: u32,
    event: u32,
    _data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP => {
            with_service(|service| service.on_stop());
            say(SERVICE_STOPPED);
        }
        SERVICE_CONTROL_SESSIONCHANGE if event == WTS_CONSOLE_CONNECT => {
            with_service(|service| service.on_screen_taken());
        }
        SERVICE_CONTROL_SESSIONCHANGE | SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    NO_ERROR.0
}

fn say(state: SERVICE_STATUS_CURRENT_STATE) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SESSIONCHANGE,
        ..Default::default()
    };
    let service = SERVICE_STATUS_HANDLE(STATUS.load(Ordering::SeqCst));
    // SAFETY: the handle is the one Windows gave to this service, and is never closed.
    let _ = unsafe { SetServiceStatus(service, &raw const status) };
}

/// The session on the screen of the PC. `None`: between two sign-ins there is none.
pub fn session_on_screen() -> Option<u32> {
    // SAFETY: a plain call.
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    (session != u32::MAX).then_some(session)
}
