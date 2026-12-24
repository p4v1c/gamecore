//! The feature through its routes, and which bezel a game gets.

mod routes;
mod which;

use std::{fs, io::Cursor, path::Path};

use image::{ImageFormat, Rgba, RgbaImage};
use platform::Rect;

/// 192x108, transparent at `hole`.
pub(super) fn png(hole: Rect) -> Vec<u8> {
    let is_in = |at: u32, start: i32, length: u32| (start as u32..start as u32 + length).contains(&at);
    let picture = RgbaImage::from_fn(192, 108, |x, y| {
        Rgba([1, 2, 3, if is_in(x, hole.x, hole.w) && is_in(y, hole.y, hole.h) { 0 } else { 255 }])
    });
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// 4:3 in the middle.
pub(super) const USUAL: Rect = Rect { x: 24, y: 0, w: 144, h: 108 };

pub(super) fn write(folder: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}
