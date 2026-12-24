//! Taking the foreground, which Windows gives to the program the player touched last. That is never us.

use std::{
    thread,
    time::{Duration, Instant},
};

use windows::Win32::{
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput},
        WindowsAndMessaging::{BringWindowToTop, GetForegroundWindow, IsWindow, SetForegroundWindow},
    },
};

use super::window::Window;

/// The change goes through the thread of another program.
const SETTLES: Duration = Duration::from_millis(150);

/// Whether it is in front, afterwards.
///
/// Refused, we give an empty input and ask again: the program that gave the last input may take the
/// foreground, even over a frozen window. Last, with our input joined to that of the window in front; never
/// when it or `window` does not answer, or this would wait for as long as they hang.
pub fn bring_to_front(window: Window) -> bool {
    // SAFETY: a plain call.
    if !unsafe { IsWindow(Some(window.0)) }.as_bool() {
        return false;
    }
    if window.is_minimised() {
        window.restore();
    }
    let before = in_front();
    if before == window || (take(window) && settles_on(window)) {
        return true;
    }
    give_empty_input();
    if take(window) && settles_on(window) {
        return true;
    }
    // The one that was in front before the calls above, which leave nothing there for a moment.
    if !before.0.is_invalid() && before.answers() && window.answers() {
        take_attached(before, window);
    }
    settles_on(window)
}

fn in_front() -> Window {
    // SAFETY: a plain call.
    Window(unsafe { GetForegroundWindow() })
}

fn take(window: Window) -> bool {
    // SAFETY: a plain call.
    unsafe { SetForegroundWindow(window.0) }.as_bool()
}

fn settles_on(window: Window) -> bool {
    let end = Instant::now() + SETTLES;
    while in_front() != window {
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// It moves and presses nothing.
fn give_empty_input() {
    let nothing = INPUT { r#type: INPUT_MOUSE, ..INPUT::default() };
    // SAFETY: one event with its size.
    unsafe { SendInput(&[nothing], size_of::<INPUT>() as i32) };
}

fn take_attached(before: Window, window: Window) {
    // SAFETY: a plain call.
    let (mine, theirs) = (unsafe { GetCurrentThreadId() }, before.thread());
    if theirs == 0 || theirs == mine {
        return;
    }
    // SAFETY: a plain call, undone below.
    let is_attached = unsafe { AttachThreadInput(mine, theirs, true) }.as_bool();
    // SAFETY: a plain call.
    let _ = unsafe { BringWindowToTop(window.0) };
    take(window);
    if is_attached {
        // SAFETY: undoes the call above.
        let _ = unsafe { AttachThreadInput(mine, theirs, false) };
    }
}
