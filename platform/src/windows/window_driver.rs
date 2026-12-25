//! Windows: the windows of a program by its process, its menus through UI Automation.

mod menus;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW, VK_F11},
            Shell::{ITaskbarList2, TaskbarList},
            WindowsAndMessaging::{
                FindWindowW, GetForegroundWindow, GetSystemMetrics, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
                SW_HIDE, SW_SHOWNA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
                ShowWindowAsync, WM_KEYDOWN, WM_KEYUP,
            },
        },
    },
    core::{Interface, w},
};

use super::{
    com,
    game_windows::{
        front,
        window::{RealPixels, Window, every_window},
    },
};
use crate::{DrivenWindow, Error, Place, Result, Wanted, WindowDriver};

/// In what a key message says of it: it was down, and it goes up.
const LET_GO: isize = 0xc000_0000;

#[derive(Default)]
pub struct WindowsWindowDriver;

fn window(id: u64) -> Window {
    Window(HWND(id as usize as *mut _))
}

impl WindowDriver for WindowsWindowDriver {
    fn screen(&self) -> Result<Place> {
        let _real = RealPixels::new();
        // SAFETY: plain calls.
        let (right, bottom) =
            (unsafe { GetSystemMetrics(SM_CXSCREEN) }, unsafe { GetSystemMetrics(SM_CYSCREEN) });
        Ok(Place { left: 0, top: 0, right, bottom })
    }

    fn windows(&self, process: u32) -> Result<Vec<DrivenWindow>> {
        let its = every_window().into_iter().filter(|window| window.process() == process);
        Ok(its.map(|window| DrivenWindow { id: window.0.0 as usize as u64, title: window.title() }).collect())
    }

    fn in_front(&self) -> Result<Option<u64>> {
        // SAFETY: a plain call.
        let front = unsafe { GetForegroundWindow() };
        Ok((!front.is_invalid()).then_some(front.0 as usize as u64))
    }

    fn bring_to_front(&self, id: u64) -> Result<()> {
        front::bring_to_front(window(id));
        if let Err(error) = over_the_taskbar(window(id)) {
            log::debug!("the taskbar may show over the game: {error}");
        }
        Ok(())
    }

    fn place(&self, id: u64, at: Place) -> Result<()> {
        let _real = RealPixels::new();
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        // SAFETY: a plain call, posted: it waits for nothing.
        unsafe { SetWindowPos(window(id).0, None, at.left, at.top, width, height, flags) }
            .map_err(Error::other)
    }

    fn show(&self, id: u64, is_shown: bool) -> Result<()> {
        let how = if is_shown { SW_SHOWNA } else { SW_HIDE };
        // SAFETY: a plain call that waits for nothing. It answers whether the window was shown before.
        let _ = unsafe { ShowWindowAsync(window(id).0, how) };
        Ok(())
    }

    fn is_fullscreen(&self, id: u64) -> Result<bool> {
        let _real = RealPixels::new();
        Ok(window(id).fills_its_monitor())
    }

    fn hold_f11(&self, id: u64, is_down: bool) -> Result<()> {
        // SAFETY: a plain call.
        let scan = unsafe { MapVirtualKeyW(VK_F11.0.into(), MAPVK_VK_TO_VSC) };
        let about = (scan as isize) << 16 | 1;
        let (what, about) = if is_down { (WM_KEYDOWN, about) } else { (WM_KEYUP, about | LET_GO) };
        // SAFETY: posted, so nothing waits, and no pointer is in it.
        unsafe { PostMessageW(Some(window(id).0), what, WPARAM(VK_F11.0.into()), LPARAM(about)) }
            .map_err(Error::other)
    }

    fn press_menu(&self, id: u64, _title: Wanted<'_>, path: &[Wanted<'_>]) -> Result<()> {
        menus::press(window(id).0, path)
    }
}

/// On a PC that keeps its desktop, the taskbar gives way to a window as large as the screen. A column of it
/// is not: Windows is told to take it for one.
fn over_the_taskbar(window: Window) -> windows::core::Result<()> {
    // SAFETY: two constant texts.
    if unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_err() {
        return Ok(());
    }
    com::ensure();
    // SAFETY: COM is ready on this thread.
    let taskbar: ITaskbarList2 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }?;
    let first: windows::Win32::UI::Shell::ITaskbarList = taskbar.cast()?;
    // SAFETY: a plain call.
    unsafe { first.HrInit() }?;
    // SAFETY: a plain call.
    unsafe { taskbar.MarkFullscreenWindow(window.0, true) }
}
