//! Lights the screen and darkens it, while the PC keeps running.

use std::{
    ffi::c_void,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, LPARAM, WPARAM},
        Graphics::Gdi::{
            DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, EnumDisplayDevicesW,
        },
        System::{
            Power::{
                ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, POWER_REQUEST_TYPE, PowerClearRequest,
                PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
                SetThreadExecutionState,
            },
            SystemInformation::GetTickCount,
            SystemServices::POWER_REQUEST_CONTEXT_VERSION,
            Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0},
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetLastInputInfo, INPUT, INPUT_0, INPUT_MOUSE, LASTINPUTINFO, MOUSEEVENTF_MOVE, MOUSEINPUT,
                SendInput,
            },
            WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND},
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

use crate::{Error, Result};

const LIT: isize = -1;
const DARK: isize = 2;

/// Dark, and the PC kept awake. `stays_lit`: the screen would take the PC to sleep with it, so it is held on
/// instead, and the interface is black.
pub fn darken(stays_lit: bool) -> Result<()> {
    if stays_lit {
        return hold(&[PowerRequestDisplayRequired, PowerRequestSystemRequired]);
    }
    hold(&[PowerRequestSystemRequired])?;
    ask_monitor(DARK)
}

/// Dark and nothing held: the way into Modern Standby, which no function enters.
pub fn let_go() -> Result<()> {
    hold(&[])?;
    ask_monitor(DARK)
}

pub fn light() -> Result<()> {
    // All of them, whatever one answers: the mouse is what lights a monitor that Windows itself has turned off.
    let steps = [hold(&[]), ask_monitor(LIT), move_mouse_by_nothing(), signal_activity()];
    steps.into_iter().collect()
}

/// Starts both idle timers again. Without ES_CONTINUOUS nothing is held: a hold would belong to a thread of a
/// pool, and outlive what it was for.
pub fn signal_activity() -> Result<()> {
    // SAFETY: only two flags are given.
    let before = unsafe { SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
    if before.0 == 0 { Err(Error::other("SetThreadExecutionState refused")) } else { Ok(()) }
}

/// Since the last key, mouse move or touch; pads are no input for Windows. `None`: it does not say.
pub fn since_input() -> Option<Duration> {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `last` says its own size and outlives the call.
    let is_known = unsafe { GetLastInputInfo(&raw mut last) }.as_bool();
    // SAFETY: takes nothing.
    let now = unsafe { GetTickCount() };
    // Both start again from 0 every 49.7 days.
    is_known.then(|| Duration::from_millis(now.wrapping_sub(last.dwTime).into()))
}

/// Whether a monitor shows the desktop.
pub fn is_any_active() -> bool {
    devices(PCWSTR::null())
        .filter(|adapter| adapter.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP))
        .any(|adapter| {
            let name = HSTRING::from_wide(&adapter.DeviceName);
            let name = HSTRING::from(name.to_string_lossy().trim_end_matches('\0'));
            devices(PCWSTR(name.as_ptr())).any(|monitor| monitor.StateFlags.contains(DISPLAY_DEVICE_ACTIVE))
        })
}

/// The adapters, or the monitors of the adapter `parent`, whose name must outlive what this gives.
fn devices(parent: PCWSTR) -> impl Iterator<Item = DISPLAY_DEVICEW> {
    (0..).map_while(move |index| {
        let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: `device` says its own size; `parent` is null or a text that ends with a zero.
        unsafe { EnumDisplayDevicesW(parent, index, &raw mut device, 0) }.as_bool().then_some(device)
    })
}

/// Posted, not sent: a window that hangs must not hold this up.
fn ask_monitor(state: isize) -> Result<()> {
    let (what, state) = (WPARAM(SC_MONITORPOWER as usize), LPARAM(state));
    // SAFETY: a message without a pointer.
    unsafe { PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, what, state) }.map_err(refused)
}

fn move_mouse_by_nothing() -> Result<()> {
    let mouse = MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() };
    let event = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: mouse } };
    // SAFETY: one event, with the size of its type.
    let sent = unsafe { SendInput(&[event], size_of::<INPUT>() as i32) };
    if sent == 1 { Ok(()) } else { Err(refused(windows::core::Error::from_thread())) }
}

fn refused(error: windows::core::Error) -> Error {
    Error::other(error.message())
}

/// One power request for the whole program, which Windows drops with it.
struct Request {
    handle: *mut c_void,
    held: Vec<POWER_REQUEST_TYPE>,
}

// SAFETY: a handle of the kernel is valid on every thread.
unsafe impl Send for Request {}

static REQUEST: Mutex<Option<Request>> = Mutex::new(None);

/// Holds exactly these.
fn hold(kinds: &[POWER_REQUEST_TYPE]) -> Result<()> {
    let mut request = REQUEST.lock().unwrap_or_else(PoisonError::into_inner);
    if request.is_none() && kinds.is_empty() {
        return Ok(());
    }
    if request.is_none() {
        *request = Some(Request { handle: create_request()?, held: Vec::new() });
    }
    let Some(request) = request.as_mut() else { return Ok(()) };
    let handle = HANDLE(request.handle);
    for kind in kinds {
        if !request.held.contains(kind) {
            // SAFETY: the handle is ours and is never closed.
            unsafe { PowerSetRequest(handle, *kind) }.map_err(refused)?;
            request.held.push(*kind);
        }
    }
    let (kept, dropped): (Vec<_>, Vec<_>) = request.held.iter().partition(|kind| kinds.contains(kind));
    for kind in dropped {
        // SAFETY: as above, and it is held.
        unsafe { PowerClearRequest(handle, kind) }.map_err(refused)?;
    }
    request.held = kept;
    Ok(())
}

fn create_request() -> Result<*mut c_void> {
    let reason = w!("GameCore: the screen is dark, the console keeps running");
    let context = REASON_CONTEXT {
        Version: POWER_REQUEST_CONTEXT_VERSION,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(reason.as_ptr().cast_mut()) },
    };
    // SAFETY: the flag says which member of the union is set; Windows copies the text and does not write it.
    unsafe { PowerCreateRequest(&raw const context) }.map(|handle| handle.0).map_err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R17
    #[test]
    fn holds_do_not_stack_and_lighting_drops_them_all() {
        let held = || REQUEST.lock().unwrap().as_ref().map_or(0, |request| request.held.len());
        for _ in 0..2 {
            // A virtual machine has no such request, and nothing to hold.
            if hold(&[PowerRequestDisplayRequired, PowerRequestSystemRequired]).is_err() {
                return;
            }
            assert_eq!(held(), 2);
        }
        hold(&[PowerRequestSystemRequired]).unwrap();
        assert_eq!(held(), 1);
        hold(&[]).unwrap();
        assert_eq!(held(), 0);
    }
}
