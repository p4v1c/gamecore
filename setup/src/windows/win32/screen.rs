//! What is on the screen of this sign-in, and what Windows may put over it.

use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, WPARAM},
        Graphics::Gdi::{COLOR_DESKTOP, SetSysColors},
        UI::{
            Input::KeyboardAndMouse::GetAsyncKeyState,
            WindowsAndMessaging::{
                EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GetSystemMetrics, GetWindowLongPtrW,
                GetWindowThreadProcessId, IsWindowVisible, LWA_ALPHA, MB_ICONERROR, MB_SETFOREGROUND,
                PostMessageW, SM_SHUTTINGDOWN, SPI_SETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_ACTION,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursorPos, SetLayeredWindowAttributes,
                SetWindowLongPtrW, SystemParametersInfoW, WM_USER, WS_EX_LAYERED,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

use super::text::{from_wide, wide};

/// The taskbar's own "Exit Explorer": Ctrl+Shift and a right click on it.
const EXIT_EXPLORER: u32 = WM_USER + 436;
const DESKTOP_READOBJECTS: u32 = 1;
/// `UOI_NAME`.
const NAME: i32 = 2;
/// `SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX`.
const NO_BOXES: u32 = 0x8001;

windows::core::link!("user32.dll" "system" fn OpenInputDesktop(flags: u32, inherits: BOOL, access: u32) -> HANDLE);
windows::core::link!("user32.dll" "system" fn CloseDesktop(desktop: HANDLE) -> BOOL);
windows::core::link!("user32.dll" "system" fn GetUserObjectInformationW(object: HANDLE, what: i32, place: *mut core::ffi::c_void, size: u32, needed: *mut u32) -> BOOL);
windows::core::link!("user32.dll" "system" fn MessageBoxTimeoutW(window: HWND, text: PCWSTR, title: PCWSTR, kind: u32, language: u16, limit_ms: u32) -> i32);
windows::core::link!("kernel32.dll" "system" fn SetErrorMode(mode: u32) -> u32);

/// Windows signs out, restarts or switches off.
pub fn is_ending() -> bool {
    // SAFETY: a plain call.
    let is_ending = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) };
    is_ending != 0
}

fn taskbar() -> Option<HWND> {
    // SAFETY: the name ends with a zero.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()
}

/// Explorer runs as the desktop, and not only as a window of folders.
pub fn has_taskbar() -> bool {
    taskbar().is_some()
}

pub fn ask_explorer_to_leave() {
    if let Some(taskbar) = taskbar() {
        // SAFETY: a message without a pointer.
        let _ = unsafe { PostMessageW(Some(taskbar), EXIT_EXPLORER, WPARAM(0), LPARAM(0)) };
    }
}

/// The screen shows the player's desktop, and not the one where Windows signs in and asks for passwords.
pub fn shows_the_players_desktop() -> bool {
    // SAFETY: a plain call.
    let desktop = unsafe { OpenInputDesktop(0, false.into(), DESKTOP_READOBJECTS) };
    if desktop.is_invalid() {
        return false;
    }
    let (mut name, mut needed) = ([0_u16; 64], 0);
    let size = size_of_val(&name) as u32;
    // SAFETY: the desktop is open; the place has the size that is given.
    let _ =
        unsafe { GetUserObjectInformationW(desktop, NAME, name.as_mut_ptr().cast(), size, &raw mut needed) };
    // SAFETY: opened above, and closed once.
    let _ = unsafe { CloseDesktop(desktop) };
    from_wide(&name) == "Default"
}

/// A key or a button is down.
pub fn is_touched() -> bool {
    // SAFETY: a plain call.
    (1..255).any(|key| unsafe { GetAsyncKeyState(key) } < 0)
}

/// How much one sees of the window Windows signs in and out with. It outlives our programs at the end of a
/// session, so that covering it is not enough there.
pub fn set_sign_in_alpha(alpha: u8) {
    let mut after = None;
    loop {
        // SAFETY: the name ends with a zero; `after` is the window found before.
        let found = unsafe { FindWindowExW(None, after, w!("LogonUI Logon Window"), PCWSTR::null()) };
        let Ok(window) = found else { return };
        after = Some(window);
        // SAFETY: a window that has gone meanwhile answers nothing.
        let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
        let layered = WS_EX_LAYERED.0 as isize;
        if style & layered == 0 {
            if alpha == u8::MAX {
                continue;
            }
            // SAFETY: as above.
            unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, style | layered) };
        }
        // SAFETY: as above.
        let _ = unsafe { SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA) };
    }
}

/// Black behind everything and the pointer in the corner, for this sign-in only: nothing goes in the profile.
pub fn make_plain() {
    let (what, black) = (COLOR_DESKTOP.0, COLORREF(0));
    // SAFETY: one colour is given for one element.
    let _ = unsafe { SetSysColors(1, &raw const what, &raw const black) };
    set_wallpaper("");
    // SAFETY: a plain call. Windows keeps it on the screen.
    let _ = unsafe { SetCursorPos(32767, 32767) };
}

/// Until the end of this sign-in.
pub fn set_wallpaper(path: &str) {
    let mut path = wide(path);
    let place = path.as_mut_ptr().cast();
    let _ = system_setting(SPI_SETDESKWALLPAPER, 0, place);
}

fn system_setting(
    what: SYSTEM_PARAMETERS_INFO_ACTION,
    size: u32,
    place: *mut core::ffi::c_void,
) -> Result<()> {
    // SAFETY: each caller gives the place this question asks for, and its size. 0: not in the profile.
    unsafe { SystemParametersInfoW(what, size, Some(place), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }?;
    Ok(())
}

/// A help for the keyboard with a shortcut of its own: five times Shift asks a question over a game.
pub struct AccessibilityKey {
    /// Under `Control Panel\Accessibility` in the profile.
    pub key: &'static str,
    /// `SPI_GET...`; to set it is the next number.
    ask: u32,
    /// Numbers in its structure: the size, the flags, and others we leave alone.
    numbers: usize,
}

pub const ACCESSIBILITY_KEYS: [AccessibilityKey; 3] = [
    AccessibilityKey { key: "StickyKeys", ask: 0x3A, numbers: 2 },
    AccessibilityKey { key: "ToggleKeys", ask: 0x34, numbers: 2 },
    AccessibilityKey { key: "Keyboard Response", ask: 0x32, numbers: 6 },
];

impl AccessibilityKey {
    /// Changes its flags until the end of this sign-in.
    pub fn change(&self, flags: impl FnOnce(u32) -> u32) -> Result<()> {
        let mut data = vec![0_u32; self.numbers];
        let size = size_of_val(data.as_slice()) as u32;
        if let Some(first) = data.first_mut() {
            *first = size;
        }
        system_setting(SYSTEM_PARAMETERS_INFO_ACTION(self.ask), size, data.as_mut_ptr().cast())?;
        if let Some(present) = data.get_mut(1) {
            *present = flags(*present);
        }
        system_setting(SYSTEM_PARAMETERS_INFO_ACTION(self.ask + 1), size, data.as_mut_ptr().cast())
    }
}

/// A box on the desktop that goes by itself: there may be only a pad to answer it.
pub fn say(text: &str, limit: std::time::Duration) {
    let kind = (MB_ICONERROR | MB_SETFOREGROUND).0;
    let limit = limit.as_millis() as u32;
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe {
        MessageBoxTimeoutW(
            HWND::default(),
            PCWSTR(HSTRING::from(text).as_ptr()),
            w!("GameCore"),
            kind,
            0,
            limit,
        )
    };
}

/// Whether one of these programs has a window one can see. Only this sign-in is looked at.
pub fn has_window(programs: &[u32]) -> bool {
    struct Search<'a> {
        programs: &'a [u32],
        is_found: bool,
    }
    /// # Safety
    /// `search` is the `Search` given to `EnumWindows` below.
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: the structure lives through `EnumWindows`, which is what calls this.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut pid = 0;
        // SAFETY: `pid` lives through the call.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        // SAFETY: a plain call.
        if search.programs.contains(&pid) && unsafe { IsWindowVisible(window) }.as_bool() {
            search.is_found = true;
        }
        (!search.is_found).into()
    }
    let mut search = Search { programs, is_found: false };
    // SAFETY: `search` lives through the call. Stopped before the end, it answers an error: that is no failure.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.is_found
}

/// A missing library or an empty drive fails the program instead of asking nobody. What we start inherits it;
/// the reports of crashes go on.
pub fn no_error_boxes() {
    // SAFETY: a plain call.
    unsafe { SetErrorMode(NO_BOXES) };
}
