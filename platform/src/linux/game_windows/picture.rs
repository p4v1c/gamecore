//! What a window shows, even under the cover.

use x11rb::{
    protocol::{
        composite::{self, Redirect},
        xproto::{ConnectionExt as _, GetImageReply, ImageFormat, Window},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::desk::Desk;
use crate::{Picture, linux::desktop_access};

const ALL_PLANES: u32 = u32::MAX;
/// Up to here a pixel in the middle of each cell is read, not the whole window: this is asked ten times a
/// second while the game loads.
const FEW: u32 = 64;
/// Lines and columns looked at in each cell of a whole window.
const SAMPLES: usize = 16;

pub fn grab(desk: &Desk, window: Window, width: u32, height: u32) -> Option<Picture> {
    if width * height <= FEW {
        grab_points(desk, window, width, height)
    } else {
        grab_all(desk, window, width, height)
    }
}

fn grab_points(desk: &Desk, window: Window, width: u32, height: u32) -> Option<Picture> {
    let size = desk.connection.get_geometry(window).ok()?.reply().ok()?;
    let middle = |cell: u32, cells: u32, length: u16| {
        i16::try_from((2 * cell + 1) * u32::from(length) / (2 * cells)).ok()
    };
    let mut rgb = Vec::new();
    for row in 0..height {
        for column in 0..width {
            let (x, y) = (middle(column, width, size.width)?, middle(row, height, size.height)?);
            let image = desk.connection.get_image(ImageFormat::Z_PIXMAP, window, x, y, 1, 1, ALL_PLANES);
            let image = image.ok()?.reply().ok()?;
            rgb.extend(Pixels::of(desk, &image, 1)?.at(0, 0)?);
        }
    }
    Some(Picture { width, height, rgb })
}

fn grab_all(desk: &Desk, window: Window, width: u32, height: u32) -> Option<Picture> {
    let size = desk.connection.get_geometry(window).ok()?.reply().ok()?;
    let format = ImageFormat::Z_PIXMAP;
    let image = desk.connection.get_image(format, window, 0, 0, size.width, size.height, ALL_PLANES);
    let image = image.ok()?.reply().ok()?;
    let pixels = Pixels::of(desk, &image, size.width.into())?;
    scale(&|x, y| pixels.at(x, y), [size.width.into(), size.height.into()], width, height)
}

/// The mean of each cell.
fn scale(
    pixel: &dyn Fn(usize, usize) -> Option<[u8; 3]>,
    size: [usize; 2],
    width: u32,
    height: u32,
) -> Option<Picture> {
    let (cells, rows) = (width as usize, height as usize);
    let span = |cell: usize, cells: usize, length: usize| {
        let start = cell * length / cells;
        let end = ((cell + 1) * length / cells).max(start + 1).min(length);
        (start..end).step_by(((end - start) / SAMPLES).max(1))
    };
    let mut rgb = Vec::with_capacity(cells * rows * 3);
    for row in 0..rows {
        for cell in 0..cells {
            let mut sum = [0_u32; 3];
            let mut count = 0;
            for y in span(row, rows, size[1]) {
                for x in span(cell, cells, size[0]) {
                    for (sum, colour) in sum.iter_mut().zip(pixel(x, y)?) {
                        *sum += u32::from(colour);
                    }
                    count += 1;
                }
            }
            rgb.extend(sum.map(|sum| u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX)));
        }
    }
    Some(Picture { width, height, rgb })
}

struct Pixels<'a> {
    bytes: &'a [u8],
    width: usize,
    masks: [u32; 3],
}

impl<'a> Pixels<'a> {
    fn of(desk: &Desk, image: &'a GetImageReply, width: usize) -> Option<Self> {
        // Four bytes a pixel, as every display of these last twenty years. Others are not read.
        let is_known = image.depth >= 24;
        is_known.then_some(Self { bytes: &image.data, width, masks: desk.colours(image.visual)? })
    }

    fn at(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        let start = (y * self.width + x) * 4;
        let bytes = self.bytes.get(start..start + 4)?;
        let pixel = u32::from_le_bytes(bytes.try_into().ok()?);
        Some(self.masks.map(|mask| {
            let value = u64::from(pixel & mask) >> mask.trailing_zeros();
            let most = u64::from(mask) >> mask.trailing_zeros();
            u8::try_from(value * 255 / most.max(1)).unwrap_or(u8::MAX)
        }))
    }
}

/// Sends the window through the compositor again for as long as the connection given back is kept.
pub fn redirect(window: Window) -> Option<RustConnection> {
    let (own, _) = desktop_access::connect().ok()?;
    composite::redirect_window(&own, window, Redirect::AUTOMATIC).ok()?.check().ok()?;
    own.sync().ok()?;
    Some(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_the_mean_of_its_cells() {
        // Left half white, right half black.
        let pixel = |x: usize, _: usize| Some([if x < 960 { 255 } else { 0 }; 3]);
        let picture = scale(&pixel, [1920, 1080], 4, 2).unwrap();
        let row = [[255_u8; 6], [0; 6]].concat();
        assert_eq!(picture.rgb, [row.clone(), row].concat());
        let grey = scale(&pixel, [1920, 1080], 1, 1).unwrap();
        assert!((120..=135).contains(&grey.rgb[0]));
    }

    #[test]
    fn colours_are_read_through_their_masks() {
        let at =
            |pixel: u32, masks| Pixels { bytes: &pixel.to_le_bytes(), width: 1, masks }.at(0, 0).unwrap();
        assert_eq!(at(0x0011_2233, [0xff_0000, 0xff00, 0xff]), [0x11, 0x22, 0x33]);
        assert_eq!(at(1023 << 20, [1023 << 20, 1023 << 10, 1023]), [255, 0, 0]);
    }

    #[test]
    fn a_window_smaller_than_the_picture_is_still_read() {
        assert_eq!(scale(&|_, _| Some([9; 3]), [2, 2], 48, 27).unwrap().rgb.len(), 48 * 27 * 3);
    }
}
