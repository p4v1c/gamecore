//! A black window over, or under, every screen: the desktop of the console, the curtain and the notice of an
//! update. It takes no focus, has no button in the taskbar and hides the pointer.

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET,
            DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DeleteObject, DrawTextW, EndPaint, GetStockObject, HBRUSH,
            HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            UpdateWindow,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
                GetSystemMetrics, HWND_BOTTOM, HWND_TOPMOST, LWA_ALPHA, MSG, RegisterClassW,
                SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE,
                SWP_NOACTIVATE, SWP_SHOWWINDOW, SetCursor, SetLayeredWindowAttributes, SetTimer,
                SetWindowPos, ShowWindow, WM_DISPLAYCHANGE, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSW,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

/// Chromium takes a window under an opaque one for hidden, and does not paint: the interface that starts
/// under the notice stayed black for good, even once the notice had gone.
const NEARLY_OPAQUE: u8 = 252;
const WHITE: COLORREF = COLORREF(0x00FF_FFFF);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Above everything, also above what Windows draws by itself.
    Over,
    /// Under the interface and every game.
    Under,
}

pub struct Look {
    pub class: &'static str,
    pub place: Place,
    /// In the middle of the screen.
    pub text: Option<&'static str>,
    pub tick: Duration,
}

/// Lives as long as the thread that called `run`.
#[derive(Clone, Copy)]
pub struct Window {
    handle: HWND,
    place: Place,
}

impl Window {
    /// Again at every tick: other windows come on top, and a TV may change its size.
    pub fn cover(self) {
        let order = if self.place == Place::Over { HWND_TOPMOST } else { HWND_BOTTOM };
        let [x, y, width, height] =
            [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN]
                // SAFETY: a plain call.
                .map(|what| unsafe { GetSystemMetrics(what) });
        let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { SetWindowPos(self.handle, Some(order), x, y, width, height, how) };
    }

    pub fn paint(self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { UpdateWindow(self.handle) };
    }

    pub fn hide(self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { ShowWindow(self.handle, SW_HIDE) };
    }
}

type Tick = Box<dyn FnMut(Window)>;

thread_local! {
    static TICK: RefCell<Option<Tick>> = const { RefCell::new(None) };
    static WINDOW: Cell<Option<Window>> = const { Cell::new(None) };
    static TEXT: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Makes the window, hidden, and calls `on_tick` at once, then at every tick and whenever the screens change.
/// It never comes back: one thread for one window, and the window ends with its program.
pub fn run(look: &Look, on_tick: impl FnMut(Window) + 'static) -> Result<()> {
    // SAFETY: a plain call. Every monitor in its own pixels.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let class = HSTRING::from(look.class);
    // SAFETY: a plain call; what it gives is Windows' own.
    let black = unsafe { GetStockObject(BLACK_BRUSH) };
    let kind = WNDCLASSW {
        lpfnWndProc: Some(handle),
        hbrBackground: HBRUSH(black.0),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the structure and its text live through the call; `handle` is a function of this program.
    unsafe { RegisterClassW(&raw const kind) };
    let mut style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if look.place == Place::Over {
        style |= WS_EX_TOPMOST;
    }
    if look.text.is_some() {
        style |= WS_EX_LAYERED;
    }
    TEXT.set(look.text);
    // SAFETY: the class was just registered, and the texts end with a zero.
    let made =
        unsafe { CreateWindowExW(style, &class, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None) };
    let window = Window { handle: made.context("no black window")?, place: look.place };
    if look.text.is_some() {
        // SAFETY: the window is ours, and layered.
        unsafe { SetLayeredWindowAttributes(window.handle, COLORREF(0), NEARLY_OPAQUE, LWA_ALPHA) }?;
    }
    WINDOW.set(Some(window));
    TICK.set(Some(Box::new(on_tick)));
    tick();
    // SAFETY: the window belongs to this thread. No function: the message comes to `handle`.
    unsafe { SetTimer(Some(window.handle), 1, look.tick.as_millis() as u32, None) };
    let mut message = MSG::default();
    // SAFETY: `message` lives through the call.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: filled by the call above.
        unsafe { DispatchMessageW(&raw const message) };
    }
    Ok(())
}

fn tick() {
    // Taken out while it runs: what it does may send this window a message.
    let Some(mut on_tick) = TICK.take() else { return };
    if let Some(window) = WINDOW.get() {
        on_tick(window);
    }
    TICK.set(Some(on_tick));
}

/// # Safety
/// Called by Windows, with a window of this program.
unsafe extern "system" fn handle(window: HWND, message: u32, word: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        WM_TIMER | WM_DISPLAYCHANGE => {
            tick();
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // SAFETY: a plain call: no pointer.
            unsafe { SetCursor(None) };
            LRESULT(1)
        }
        WM_PAINT if let Some(text) = TEXT.get() => {
            draw(window, text);
            LRESULT(0)
        }
        // SAFETY: handed on as Windows gave it.
        _ => unsafe { DefWindowProcW(window, message, word, long) },
    }
}

/// White, a thirty-second of the height of the screen: read from the sofa.
fn draw(window: HWND, text: &str) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: the window is ours and asked to be painted.
    let canvas = unsafe { BeginPaint(window, &raw mut paint) };
    let mut room = windows::Win32::Foundation::RECT::default();
    // SAFETY: `room` lives through the call.
    let _ = unsafe { GetClientRect(window, &raw mut room) };
    let size = -(room.bottom / 32).max(12);
    // SAFETY: the name of the font ends with a zero.
    let font = unsafe {
        CreateFontW(
            size,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    };
    // SAFETY: both are live, here and below; the former font takes its place again at the end.
    let former = unsafe { SelectObject(canvas, HGDIOBJ(font.0)) };
    // SAFETY: the canvas is live.
    unsafe { SetTextColor(canvas, WHITE) };
    // SAFETY: the canvas is live.
    unsafe { SetBkMode(canvas, TRANSPARENT) };
    let mut letters: Vec<u16> = text.encode_utf16().collect();
    let mut needed = room;
    // SAFETY: the canvas is live, the text and the frame live through the call: it only measures.
    unsafe { DrawTextW(canvas, &mut letters, &raw mut needed, DT_CENTER | DT_NOPREFIX | DT_CALCRECT) };
    room.top = (room.bottom - (needed.bottom - needed.top)) / 2;
    // SAFETY: as above, and it draws.
    unsafe { DrawTextW(canvas, &mut letters, &raw mut room, DT_CENTER | DT_NOPREFIX) };
    // SAFETY: as above.
    unsafe { SelectObject(canvas, former) };
    // SAFETY: made above, and no longer chosen.
    let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
    // SAFETY: ends what `BeginPaint` began.
    let _ = unsafe { EndPaint(window, &raw const paint) };
}
