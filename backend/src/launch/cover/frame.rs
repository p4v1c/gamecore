//! Whether a picture is drawn by the game, or is what a window shows before that. Spec 05 §1.5.

use platform::Picture;

/// What is read of a window to know it.
pub const CELLS: (u32, u32) = (48, 27);
/// What is read to know that it is black.
pub const GRID: (u32, u32) = (5, 5);
/// The brightest a dark pixel is.
const DARK: u8 = 24;
/// Of the grid that must be dark. The counter of an emulator may stay lit in a corner.
const BLACK_SHARE: f64 = 0.9;
/// A rest this wide and this high was not drawn. A plain margin of a real game is thinner.
const REST_SHARE: f64 = 0.1;
/// PPSSPP shows its waiting sign in a corner of this size.
const CORNER_SHARE: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Black,
    /// Something shows, but not yet the game at the size of its window.
    Unpainted,
    Painted,
}

fn is_lit(pixel: &[u8; 3]) -> bool {
    pixel.iter().any(|colour| *colour > DARK)
}

pub fn is_black(picture: &Picture) -> bool {
    let pixels = picture.rgb.as_chunks::<3>().0.iter();
    let count = pixels.len();
    let dark = pixels.filter(|pixel| !is_lit(pixel)).count();
    count > 0 && dark as f64 >= BLACK_SHARE * count as f64
}

pub fn frame_of(picture: &Picture) -> Frame {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let pixels = picture.rgb.as_chunks::<3>().0;
    let lit: Vec<(usize, usize)> = pixels
        .iter()
        .enumerate()
        .filter(|(_, pixel)| is_lit(pixel))
        .map(|(at, _)| (at % width.max(1), at / width.max(1)))
        .collect();
    if lit.is_empty() {
        return Frame::Black;
    }
    let is_in_ring = |(x, y): &(usize, usize)| *x == 0 || *y == 0 || x + 1 == width || y + 1 == height;
    let near = |at: usize, length: usize| (at as f64) < CORNER_SHARE * length as f64;
    let far = |at: usize, length: usize| at as f64 >= (1.0 - CORNER_SHARE) * length as f64;
    let is_in_one_corner = [near as fn(_, _) -> _, far].iter().any(|side| {
        [near as fn(_, _) -> _, far]
            .iter()
            .any(|end| lit.iter().all(|(x, y)| side(*x, width) && end(*y, height)))
    });
    if lit.iter().all(is_in_ring) || is_in_one_corner || has_rest(pixels, width, height) {
        Frame::Unpainted
    } else {
        Frame::Painted
    }
}

/// One flat light colour along the right and along the bottom: what a picture drawn at the old size, in the
/// top left corner, leaves of a window that has grown.
fn has_rest(pixels: &[[u8; 3]], width: usize, height: usize) -> bool {
    let colour = |pixel: &[u8; 3]| pixel.iter().map(|value| value / 16).collect::<Vec<_>>();
    let Some(last) = pixels.last().filter(|pixel| is_lit(pixel)) else { return false };
    let flat = colour(last);
    let is_flat = |x: usize, y: usize| pixels.get(y * width + x).is_some_and(|pixel| colour(pixel) == flat);
    let columns = (0..width).rev().take_while(|x| (0..height).all(|y| is_flat(*x, y))).count();
    let rows = (0..height).rev().take_while(|y| (0..width).all(|x| is_flat(x, *y))).count();
    columns as f64 >= REST_SHARE * width as f64 && rows as f64 >= REST_SHARE * height as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: [u8; 3] = [0; 3];
    const GREY: [u8; 3] = [200; 3];

    fn draw(colour: impl Fn(u32, u32) -> [u8; 3]) -> Picture {
        let (width, height) = CELLS;
        let rgb = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| colour(x, y));
        Picture { width, height, rgb: rgb.collect() }
    }

    fn varied(x: u32, y: u32) -> [u8; 3] {
        [(x * 5) as u8, (y * 9) as u8, 90]
    }

    // spec 05 R48
    #[test]
    fn a_frame_is_the_game_only_when_it_is_drawn_at_full_size() {
        assert_eq!(frame_of(&draw(|_, _| BLACK)), Frame::Black);
        assert_eq!(frame_of(&draw(varied)), Frame::Painted);
        // The game's first picture, at 1280 by 720 in a window of 1920 by 1080, over a grey rest.
        let old_size = draw(|x, y| if x < 32 && y < 18 { varied(x, y) } else { GREY });
        assert_eq!(frame_of(&old_size), Frame::Unpainted);
        let old_edge = draw(|x, y| if x == 0 || y == 26 { GREY } else { BLACK });
        assert_eq!(frame_of(&old_edge), Frame::Unpainted);
    }

    // spec 05 R48
    #[test]
    fn a_waiting_sign_in_a_corner_is_not_the_game() {
        assert_eq!(frame_of(&draw(|x, y| if x > 42 && y > 23 { GREY } else { BLACK })), Frame::Unpainted);
        assert_eq!(frame_of(&draw(|x, y| if x < 5 && y > 23 { GREY } else { BLACK })), Frame::Unpainted);
        // Two corners: a game with two scores.
        let scores = draw(|x, y| if !(5..=42).contains(&x) && y < 4 { GREY } else { BLACK });
        assert_eq!(frame_of(&scores), Frame::Painted);
    }

    #[test]
    fn a_light_game_with_a_thin_margin_is_painted() {
        let margin = draw(|x, y| if x > 45 || y > 25 { GREY } else { varied(x, y) });
        assert_eq!(frame_of(&margin), Frame::Painted);
    }

    #[test]
    fn black_forgives_a_counter_in_a_corner() {
        let grid = |lit: usize| Picture {
            width: 5,
            height: 5,
            rgb: (0..25).flat_map(|at| if at < lit { GREY } else { BLACK }).collect(),
        };
        assert!(is_black(&grid(0)) && is_black(&grid(2)));
        assert!(!is_black(&grid(3)));
        assert!(!is_black(&Picture { width: 0, height: 0, rgb: Vec::new() }));
    }
}
