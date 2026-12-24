//! Where the game shows through a bezel, measured on the picture itself: the numbers in the player's
//! `overlays.json` are never updated, and once were 192 pixels wrong.

use std::{fs, io::Cursor, path::Path, time::SystemTime};

use image::{ImageFormat, ImageReader, Limits};
use platform::Rect;
use serde::Serialize;

use crate::App;

/// Less than half opaque is the hole.
const OPAQUE: u8 = 128;
/// A hole that is nearly all of the picture decorates nothing: a torn download looks like that.
const MOST: f64 = 0.995;
/// A 4K TV has 3840. A small file can hold a picture that takes all the memory.
const LARGEST_SIDE: u32 = 4096;
/// For one decoded picture: 4K with 16 bits a colour takes 66 MB.
const MOST_MEMORY: u64 = 96 * 1024 * 1024;

/// A rectangle, and the size of what it was measured in: a pack made for 1280x960 fits a TV too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Hole {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub frame_w: u32,
    pub frame_h: u32,
}

/// The answer for one file, as long as its date and its size are the same.
pub type Measured = ((SystemTime, u64), Option<Hole>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Size {
    pub w: u32,
    pub h: u32,
}

impl Hole {
    /// `None`: no hole, or a picture that cannot be read. The caller then uses the declared one.
    pub fn in_png(bytes: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
        let mut limits = Limits::default();
        limits.max_image_width = Some(LARGEST_SIDE);
        limits.max_image_height = Some(LARGEST_SIDE);
        limits.max_alloc = Some(MOST_MEMORY);
        reader.limits(limits);
        let picture =
            reader.decode().inspect_err(|error| log::info!("a bezel cannot be read: {error}")).ok()?;
        if !picture.color().has_alpha() {
            return None;
        }
        let picture = picture.into_rgba8();
        let clear = picture.enumerate_pixels().filter(|(.., pixel)| pixel.0[3] < OPAQUE);
        let found = around(clear.map(|(x, y, _)| (x, y)))?;
        let (frame_w, frame_h) = picture.dimensions();
        let share = f64::from(found.w) * f64::from(found.h) / (f64::from(frame_w) * f64::from(frame_h));
        let hole = Self { x: found.x as u32, y: found.y as u32, w: found.w, h: found.h, frame_w, frame_h };
        (share <= MOST).then_some(hole)
    }

    /// The same, remembered. Blocks.
    pub fn of_file(app: &App, png: &Path) -> Option<Self> {
        let about = fs::metadata(png).ok()?;
        let stamp = (about.modified().ok()?, about.len());
        if let Some((seen, hole)) = super::lock(&app.bezels.holes).get(png)
            && *seen == stamp
        {
            return *hole;
        }
        let hole = Self::in_png(&fs::read(png).ok()?);
        super::lock(&app.bezels.holes).insert(png.to_owned(), (stamp, hole));
        hole
    }

    /// In the pixels of a window the picture is stretched over.
    pub fn stretched_to(&self, window: Size) -> Rect {
        let across = |length: u32| f64::from(length) * f64::from(window.w) / f64::from(self.frame_w.max(1));
        let down = |length: u32| f64::from(length) * f64::from(window.h) / f64::from(self.frame_h.max(1));
        // As Python rounds: corrections on the players' disks are filed under these numbers.
        let round = |length: f64| length.round_ties_even() as u32;
        Rect {
            x: round(across(self.x)) as i32,
            y: round(down(self.y)) as i32,
            // Without a hole nobody would see the game.
            w: round(across(self.w)).max(1),
            h: round(down(self.h)).max(1),
        }
    }
}

/// The smallest rectangle that holds all these points.
pub fn around(points: impl Iterator<Item = (u32, u32)>) -> Option<Rect> {
    let edges = points.fold(None, |edges, (x, y)| {
        let (left, top, right, bottom) = edges.unwrap_or((x, y, x, y));
        Some((x.min(left), y.min(top), x.max(right), y.max(bottom)))
    });
    let (left, top, right, bottom) = edges?;
    Some(Rect { x: left as i32, y: top as i32, w: right - left + 1, h: bottom - top + 1 })
}

#[cfg(test)]
mod tests {
    use image::{GrayAlphaImage, ImageEncoder, Rgba, RgbaImage, codecs::png};

    use super::*;

    /// A frame with a transparent rectangle.
    fn picture(size: (u32, u32), hole: Rect) -> RgbaImage {
        let is_in = |at: u32, start: i32, length: u32| (start as u32..start as u32 + length).contains(&at);
        RgbaImage::from_fn(size.0, size.1, |x, y| {
            let is_clear = is_in(x, hole.x, hole.w) && is_in(y, hole.y, hole.h);
            Rgba([x as u8, y as u8, 7, if is_clear { 0 } else { 255 }])
        })
    }

    fn written(picture: &RgbaImage, filter: png::FilterType) -> Vec<u8> {
        let mut bytes = Vec::new();
        let encoder = png::PngEncoder::new_with_quality(&mut bytes, png::CompressionType::Fast, filter);
        let (w, h) = picture.dimensions();
        encoder.write_image(picture, w, h, image::ExtendedColorType::Rgba8).unwrap();
        bytes
    }

    const INSIDE: Rect = Rect { x: 30, y: 6, w: 130, h: 90 };

    #[test]
    fn the_hole_of_a_picture_is_read_whatever_its_filter() {
        use png::FilterType::{Avg, NoFilter, Paeth, Sub, Up};
        let wanted = Hole { x: 30, y: 6, w: 130, h: 90, frame_w: 192, frame_h: 108 };
        for filter in [NoFilter, Sub, Up, Avg, Paeth] {
            assert_eq!(
                Hole::in_png(&written(&picture((192, 108), INSIDE), filter)),
                Some(wanted),
                "{filter:?}"
            );
        }
    }

    #[test]
    fn grey_with_transparency_is_read_too() {
        let mut grey = GrayAlphaImage::from_pixel(10, 10, image::LumaA([9, 255]));
        grey.put_pixel(4, 5, image::LumaA([9, 0]));
        let mut bytes = Cursor::new(Vec::new());
        grey.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let hole = Hole { x: 4, y: 5, w: 1, h: 1, frame_w: 10, frame_h: 10 };
        assert_eq!(Hole::in_png(bytes.get_ref()), Some(hole));
    }

    #[test]
    fn a_picture_without_a_hole_or_that_is_all_hole_has_none() {
        let hole = |hole| Hole::in_png(&written(&picture((64, 64), hole), png::FilterType::Sub));
        assert_eq!(hole(Rect { x: 0, y: 0, w: 0, h: 0 }), None);
        assert_eq!(hole(Rect { x: 0, y: 0, w: 64, h: 64 }), None);
    }

    #[test]
    fn a_file_that_is_no_whole_picture_has_no_hole() {
        let bytes = written(&picture((192, 108), INSIDE), png::FilterType::Sub);
        assert_eq!(Hole::in_png(&bytes[..bytes.len() / 2]), None);
        assert_eq!(Hole::in_png(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(Hole::in_png(b"<html>"), None);
    }

    #[test]
    fn a_picture_wider_than_any_tv_is_refused() {
        let hole = |width| {
            let picture = picture((width, 2), Rect { x: 1, y: 0, w: 2, h: 2 });
            Hole::in_png(&written(&picture, png::FilterType::Sub)).is_some()
        };
        assert!(hole(4096) && !hole(4097));
    }

    #[test]
    fn a_picture_that_would_take_all_the_memory_is_refused() {
        let mut bytes = written(&picture((8, 8), Rect { x: 1, y: 1, w: 2, h: 2 }), png::FilterType::Sub);
        // The width, in the first block, and its sum.
        bytes[16..20].copy_from_slice(&1_000_000_u32.to_be_bytes());
        let sum = crc32fast::hash(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&sum.to_be_bytes());
        assert_eq!(Hole::in_png(&bytes), None);
    }

    // spec 05 R68
    #[test]
    fn a_pack_cut_for_a_smaller_frame_still_lands_on_the_game() {
        let hole = Hole { x: 160, y: 0, w: 960, h: 720, frame_w: 1280, frame_h: 720 };
        let full_hd = Size { w: 1920, h: 1080 };
        assert_eq!(hole.stretched_to(full_hd), Rect { x: 240, y: 0, w: 1440, h: 1080 });
        let own = Hole { x: 240, y: 52, w: 1440, h: 968, frame_w: 1920, frame_h: 1080 };
        assert_eq!(own.stretched_to(full_hd), Rect { x: 240, y: 52, w: 1440, h: 968 });
        // Half a pixel goes to the even one, and a hole never disappears.
        let small = Hole { x: 5, y: 3, w: 0, h: 1, frame_w: 3840, frame_h: 2160 };
        assert_eq!(small.stretched_to(full_hd), Rect { x: 2, y: 2, w: 1, h: 1 });
    }
}
