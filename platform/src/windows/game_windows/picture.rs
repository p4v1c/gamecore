//! A picture of one window, taken from the window and not from the screen: the cover lies over the game.

use std::ptr::null_mut;

use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GdiFlush, HBITMAP, HDC, SelectObject,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow},
    UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT},
};

use super::window::Window;
use crate::Picture;

/// Blue, green, red and nothing.
const BYTES: usize = 4;

/// What we draw on. Given back when dropped, whatever went wrong.
struct Canvas {
    context: HDC,
    bitmap: HBITMAP,
    pixels: *const u8,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Option<Self> {
        // SAFETY: a plain call.
        let context = unsafe { CreateCompatibleDC(None) };
        if context.is_invalid() {
            return None;
        }
        let mut canvas = Self { context, bitmap: HBITMAP::default(), pixels: null_mut() };
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the rows go from the top down.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        };
        let about = BITMAPINFO { bmiHeader: header, ..BITMAPINFO::default() };
        let mut pixels = null_mut();
        // SAFETY: both structures live through the call.
        let bitmap =
            unsafe { CreateDIBSection(Some(context), &about, DIB_RGB_COLORS, &raw mut pixels, None, 0) };
        canvas.bitmap = bitmap.ok()?;
        canvas.pixels = pixels.cast();
        (!pixels.is_null()).then_some(canvas)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if !self.bitmap.is_invalid() {
            // SAFETY: our own bitmap, in no context any more.
            let _ = unsafe { DeleteObject(self.bitmap.into()) };
        }
        // SAFETY: our own context.
        let _ = unsafe { DeleteDC(self.context) };
    }
}

/// Without the title bar, which the game did not draw. `None`: it is gone, small, or cannot be read.
pub fn grab(window: Window, width: u32, height: u32) -> Option<Picture> {
    let mut inside = RECT::default();
    // SAFETY: `inside` lives through the call.
    unsafe { GetClientRect(window.0, &raw mut inside) }.ok()?;
    let (across, down) = (inside.right, inside.bottom);
    if across <= 0 || down <= 0 {
        return None;
    }
    let canvas = Canvas::new(across, down)?;
    // SAFETY: both are ours and alive.
    let before = unsafe { SelectObject(canvas.context, canvas.bitmap.into()) };
    let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
    // SAFETY: the context is ours.
    let is_drawn = unsafe { PrintWindow(window.0, canvas.context, flags) }.as_bool();
    // SAFETY: a plain call: what was asked is drawn before the pixels are read.
    let _ = unsafe { GdiFlush() };
    // SAFETY: puts back what was there, so that the bitmap can be deleted.
    unsafe { SelectObject(canvas.context, before) };
    if !is_drawn {
        return None;
    }
    let (across, down) = (across.unsigned_abs() as usize, down.unsigned_abs() as usize);
    // SAFETY: the bitmap has this many bytes and lives until `canvas` is dropped.
    let pixels = unsafe { std::slice::from_raw_parts(canvas.pixels, across * down * BYTES) };

    // The mean of each cell: a thin sign in the middle of black must not be missed.
    let edge = |at: u32, cells: u32, length: usize| at as usize * length / cells.max(1) as usize;
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        let rows = edge(y, height, down)..edge(y + 1, height, down).max(edge(y, height, down) + 1);
        for x in 0..width {
            let columns = edge(x, width, across)..edge(x + 1, width, across).max(edge(x, width, across) + 1);
            let (mut sum, mut count) = ([0usize; 3], 0);
            for row in rows.clone() {
                let cell = pixels
                    .get((row * across + columns.start) * BYTES..(row * across + columns.end) * BYTES)?;
                for pixel in cell.as_chunks::<BYTES>().0 {
                    sum.iter_mut()
                        .zip(pixel.iter().rev().skip(1))
                        .for_each(|(sum, one)| *sum += usize::from(*one));
                    count += 1;
                }
            }
            rgb.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    Some(Picture { width, height, rgb })
}
