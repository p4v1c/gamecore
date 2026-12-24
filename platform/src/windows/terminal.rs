use windows::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};

/// The console as it was.
pub struct Shown(CONSOLE_MODE);

pub fn hide() -> Option<Shown> {
    let mut before = CONSOLE_MODE::default();
    // SAFETY: the handle is the one of this process, and nobody closes it.
    let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) }.ok()?;
    // SAFETY: `before` receives the mode. A handle that is no console answers an error.
    unsafe { GetConsoleMode(input, &raw mut before) }.ok()?;
    // SAFETY: the same handle, and a mode made of its own.
    unsafe { SetConsoleMode(input, before & !ENABLE_ECHO_INPUT) }.ok()?;
    Some(Shown(before))
}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: as above.
        let Ok(input) = (unsafe { GetStdHandle(STD_INPUT_HANDLE) }) else { return };
        // SAFETY: the mode this console had.
        let _ = unsafe { SetConsoleMode(input, self.0) };
    }
}
