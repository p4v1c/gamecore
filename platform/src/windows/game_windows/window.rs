//! One window: what can be asked of it, and asked from it.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                ARW_HIDE, EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor,
                GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, HWND_TOP, IsIconic, IsWindowVisible, MINIMIZEDMETRICS,
                MINIMIZEDMETRICS_ARRANGE, PostMessageW, SMTO_ABORTIFHUNG, SPI_SETMINIMIZEDMETRICS,
                SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOOWNERZORDER,
                SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageTimeoutW, SetWindowLongPtrW,
                SetWindowPos, ShowWindowAsync, SystemParametersInfoW, WINDOW_LONG_PTR_INDEX, WM_CLOSE,
                WM_NULL, WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE,
                WS_EX_STATICEDGE, WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
                WS_SYSMENU, WS_THICKFRAME,
            },
        },
    },
    core::BOOL,
};

use crate::Place;

/// How long a window gets to answer before it counts as frozen.
const ANSWERS_MS: u32 = 200;
const FRAME: u32 = WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_SYSMENU.0;
const FRAME_EDGES: u32 = WS_EX_DLGMODALFRAME.0 | WS_EX_WINDOWEDGE.0 | WS_EX_CLIENTEDGE.0 | WS_EX_STATICEDGE.0;

/// Real pixels for this thread: a scaled display tells and takes smaller numbers otherwise.
pub struct RealPixels(DPI_AWARENESS_CONTEXT);

impl RealPixels {
    pub fn new() -> Self {
        // SAFETY: a plain call.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for RealPixels {
    fn drop(&mut self) {
        // SAFETY: gives back what the call above answered.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// It may be gone at any moment: every call on it then says nothing, or an error.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Window(pub HWND);

/// The topmost first.
pub fn every_window() -> Vec<Window> {
    unsafe extern "system" fn note(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which nobody else touches until the listing ends.
        let list = unsafe { &mut *(list.0 as *mut Vec<Window>) };
        list.push(Window(window));
        true.into()
    }
    let mut found = Vec::<Window>::new();
    // SAFETY: `found` lives through the call, which calls `note` on this thread only.
    let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut found as isize)) };
    found
}

impl Window {
    pub fn process(self) -> u32 {
        let mut pid = 0;
        // SAFETY: `pid` lives through the call.
        unsafe { GetWindowThreadProcessId(self.0, Some(&raw mut pid)) };
        pid
    }

    pub fn thread(self) -> u32 {
        // SAFETY: a plain call.
        unsafe { GetWindowThreadProcessId(self.0, None) }
    }

    pub fn is_visible(self) -> bool {
        // SAFETY: a plain call.
        unsafe { IsWindowVisible(self.0) }.as_bool()
    }

    /// What a player would call a window: seen, held by no other, not a tool, not empty.
    pub fn is_a_program(self) -> bool {
        // SAFETY: a plain call.
        let has_owner = unsafe { GetWindow(self.0, GW_OWNER) }.is_ok();
        self.is_visible()
            && !has_owner
            && self.style(GWL_EXSTYLE) & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
            && self.place().area() > 0
    }

    /// The window that holds it, through every one between.
    pub fn root(self) -> Self {
        // SAFETY: a plain call.
        Self(unsafe { GetAncestor(self.0, GA_ROOTOWNER) })
    }

    pub fn place(self) -> Place {
        let mut place = RECT::default();
        // SAFETY: `place` lives through the call. It stays empty for a window that is gone.
        let _ = unsafe { GetWindowRect(self.0, &raw mut place) };
        place_of(place)
    }

    pub fn monitor(self) -> Option<Place> {
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
        // SAFETY: a plain call.
        let monitor = unsafe { MonitorFromWindow(self.0, MONITOR_DEFAULTTONEAREST) };
        // SAFETY: the structure says its size.
        let is_found = unsafe { GetMonitorInfoW(monitor, &raw mut about) }.as_bool();
        is_found.then(|| place_of(about.rcMonitor)).filter(|place| place.area() > 0)
    }

    /// No frame and exactly the monitor.
    pub fn fills_its_monitor(self) -> bool {
        self.style(GWL_STYLE) & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0 && self.monitor() == Some(self.place())
    }

    fn style(self, which: WINDOW_LONG_PTR_INDEX) -> u32 {
        // SAFETY: a plain call.
        unsafe { GetWindowLongPtrW(self.0, which) as u32 }
    }

    /// Kept by Windows itself: a frozen window has one too.
    pub fn title(&self) -> String {
        let mut letters = [0u16; 512];
        // SAFETY: a plain call.
        let length = unsafe { GetWindowTextW(self.0, &mut letters) };
        text(&letters, length)
    }

    pub fn class(self) -> String {
        let mut letters = [0u16; 256];
        // SAFETY: a plain call.
        let length = unsafe { GetClassNameW(self.0, &mut letters) };
        text(&letters, length)
    }

    pub fn is_minimised(self) -> bool {
        // SAFETY: a plain call.
        unsafe { IsIconic(self.0) }.as_bool()
    }

    /// Its program reads its messages: it is neither frozen nor hung.
    pub fn answers(self) -> bool {
        let (nothing, flags) = ((WPARAM(0), LPARAM(0)), SMTO_ABORTIFHUNG);
        // SAFETY: an empty message, and a limit for its answer.
        let answer =
            unsafe { SendMessageTimeoutW(self.0, WM_NULL, nothing.0, nothing.1, flags, ANSWERS_MS, None) };
        answer.0 != 0
    }

    pub fn ask_to_close(self) -> windows::core::Result<()> {
        // SAFETY: posted, so nothing waits.
        unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) }
    }

    /// Asked, not done: a frozen one does it as it wakes.
    pub fn ask_to_minimise(self) {
        // Without Explorer, Windows leaves the title bar of a small window on the screen, until a program
        // asks for this as Explorer does.
        let mut hidden = MINIMIZEDMETRICS {
            cbSize: size_of::<MINIMIZEDMETRICS>() as u32,
            iArrange: MINIMIZEDMETRICS_ARRANGE(ARW_HIDE),
            ..MINIMIZEDMETRICS::default()
        };
        let (size, no_flag) = (hidden.cbSize, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        // SAFETY: the structure this action takes, with its size.
        let _ = unsafe {
            SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, size, Some((&raw mut hidden).cast()), no_flag)
        };
        // SAFETY: a plain call that waits for nothing.
        let _ = unsafe { ShowWindowAsync(self.0, SW_MINIMIZE) };
    }

    pub fn restore(self) {
        // SAFETY: a plain call that waits for nothing.
        let _ = unsafe { ShowWindowAsync(self.0, SW_RESTORE) };
    }

    /// Without its frame, over its monitor. Not the exclusive full screen, which would hide the alerts of the
    /// interface. Waits for the window's program.
    pub fn stretch(self) {
        if self.is_minimised() {
            self.restore();
        }
        for (which, frame) in [(GWL_STYLE, FRAME), (GWL_EXSTYLE, FRAME_EDGES)] {
            let style = self.style(which) & !frame;
            // SAFETY: a plain call; the program answers, as the caller saw.
            unsafe { SetWindowLongPtrW(self.0, which, style as isize) };
        }
        let Some(screen) = self.monitor() else { return };
        let (width, height) = (screen.right - screen.left, screen.bottom - screen.top);
        let flags = SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        // SAFETY: a plain call. Posted, so that it waits for nothing. The next try sees whether it was done.
        let _ =
            unsafe { SetWindowPos(self.0, Some(HWND_TOP), screen.left, screen.top, width, height, flags) };
    }
}

fn place_of(rect: RECT) -> Place {
    Place { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}

fn text(letters: &[u16], length: i32) -> String {
    let length = usize::try_from(length).unwrap_or_default();
    String::from_utf16_lossy(letters.get(..length).unwrap_or_default())
}
