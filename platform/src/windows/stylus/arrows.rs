//! One arrow per player: a small window with Windows' own arrow in it. It takes no input, so a touch under
//! its tip goes to the game, and never the front.

use std::{collections::BTreeMap, env, path::PathBuf};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, POINT, SIZE},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HDC, SelectObject,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DI_NORMAL, DestroyCursor, DestroyWindow, DrawIconEx, GetSystemMetrics, HCURSOR,
            IMAGE_CURSOR, LR_LOADFROMFILE, LoadImageW, SM_CXCURSOR, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE,
            SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{HSTRING, w},
};

use crate::{Error, Result};

/// Not the player's own: some have no transparency, and the arrow would be a black square. Its tip is the
/// corner of the picture.
const ARROW: &str = r"Cursors\aero_arrow.cur";

#[derive(Default)]
pub struct Arrows(BTreeMap<usize, HWND>);

impl Arrows {
    pub fn put(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        let known = self.0.get(&player).copied();
        let Some((x, y)) = at else {
            if let Some(window) = known {
                // SAFETY: a plain call. It answers whether the window was shown before.
                let _ = unsafe { ShowWindow(window, SW_HIDE) };
            }
            return Ok(());
        };
        let window = match known {
            Some(window) => window,
            None => {
                let window = make(x, y).map_err(Error::other)?;
                self.0.insert(player, window);
                paint(window).map_err(Error::other)?;
                window
            }
        };
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a plain call.
        unsafe { SetWindowPos(window, None, x, y, 0, 0, flags) }.map_err(Error::other)?;
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(window, SW_SHOWNA) };
        Ok(())
    }
}

impl Drop for Arrows {
    fn drop(&mut self) {
        for window in self.0.values() {
            // SAFETY: made by `make`, on this thread.
            let _ = unsafe { DestroyWindow(*window) };
        }
    }
}

fn make(x: i32, y: i32) -> windows::core::Result<HWND> {
    let kind = WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE;
    // SAFETY: a class Windows has, and constant texts.
    unsafe { CreateWindowExW(kind, w!("STATIC"), None, WS_POPUP, x, y, 0, 0, None, None, None, None) }
}

fn paint(window: HWND) -> windows::core::Result<()> {
    // SAFETY: a plain call.
    let size = unsafe { GetSystemMetrics(SM_CXCURSOR) };
    let windows = env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let file = HSTRING::from(windows.join(ARROW).as_os_str());
    // SAFETY: the text lives through the call.
    let loaded = unsafe { LoadImageW(None, &file, IMAGE_CURSOR, size, size, LR_LOADFROMFILE) }?;
    let cursor = HCURSOR(loaded.0);
    // SAFETY: a plain call.
    let canvas = unsafe { CreateCompatibleDC(None) };
    let done = draw(window, canvas, cursor, size);
    // SAFETY: made above, and used no more.
    let _ = unsafe { DeleteDC(canvas) };
    // SAFETY: loaded above, and used no more.
    let _ = unsafe { DestroyCursor(cursor) };
    done
}

fn draw(window: HWND, canvas: HDC, cursor: HCURSOR, size: i32) -> windows::core::Result<()> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size,
        // Rows from the top.
        biHeight: -size,
        biPlanes: 1,
        biBitCount: 32,
        ..BITMAPINFOHEADER::default()
    };
    let about = BITMAPINFO { bmiHeader: header, ..BITMAPINFO::default() };
    let mut pixels = std::ptr::null_mut();
    // SAFETY: both structures live through the call.
    let picture = unsafe {
        CreateDIBSection(Some(canvas), &raw const about, DIB_RGB_COLORS, &raw mut pixels, None, 0)
    }?;
    // SAFETY: a picture of ours on a canvas of ours.
    let before = unsafe { SelectObject(canvas, picture.into()) };
    // SAFETY: as above.
    let drawn = unsafe { DrawIconEx(canvas, 0, 0, cursor.into(), size, size, 0, None, DI_NORMAL) };
    let (whole, corner) = (SIZE { cx: size, cy: size }, POINT::default());
    let how = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: u8::MAX,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let shown = drawn.and_then(|()| {
        // SAFETY: every structure lives through the call.
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                None,
                Some(&raw const whole),
                Some(canvas),
                Some(&raw const corner),
                COLORREF(0),
                Some(&raw const how),
                ULW_ALPHA,
            )
        }
    });
    // SAFETY: gives back what was there.
    unsafe { SelectObject(canvas, before) };
    // SAFETY: made above, and used no more.
    let _ = unsafe { DeleteObject(picture.into()) };
    shown
}
