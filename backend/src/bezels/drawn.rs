//! Where the emulator really draws, when it is not where `overlays.json` says: a setting left on "stretch", a
//! core that letterboxes. A wrong correction is worse than none, so a picture is believed only when it looks
//! like one centred between black bars, twice.

use platform::{Picture, Rect};
use serde::Deserialize;
use serde_json::json;

use super::{
    cascade::Shelf,
    hole::{Hole, Size, around},
};
use crate::{App, foundation::errors::Result};

/// A darker pixel is a black bar.
const BLACK: u8 = 18;
/// Less of the window is the logo of a loading screen. More has no bars, but a bright title screen looks the
/// same: believing it would throw a good bezel away for ever.
const SHARE: std::ops::RangeInclusive<f64> = 0.25..=0.995;
/// Between opposite bars.
const OFF_CENTRE: i32 = 8;
/// Between two pictures, on each edge.
const APART: u32 = 4;
/// From here on the announced hole was wrong, and not only rounded.
const WORTH: u32 = 6;

/// The part of a window that is not black.
pub fn lit_part(picture: &Picture) -> Option<Hole> {
    let row = usize::try_from(picture.width).ok().filter(|width| *width > 0)? * 3;
    let lit = picture.rgb.chunks_exact(row).zip(0..).flat_map(|(line, y)| {
        let pixels = line.as_chunks::<3>().0.iter().zip(0..);
        pixels.filter(|(pixel, _)| pixel.iter().any(|colour| *colour > BLACK)).map(move |(_, x)| (x, y))
    });
    let Rect { x, y, w, h } = around(lit)?;
    Some(Hole { x: x as u32, y: y as u32, w, h, frame_w: picture.width, frame_h: picture.height })
}

/// What both pictures say, in the pixels the hole was announced in. `None`: nothing to learn.
pub fn agreed(first: Option<Hole>, second: Option<Hole>, window: Size) -> Option<Rect> {
    let same_shape = |seen: &Hole| {
        u64::from(seen.frame_w) * u64::from(window.h) == u64::from(seen.frame_h) * u64::from(window.w)
    };
    // The answer is kept for every screen: one of another shape would teach it something else.
    let [first, second] = [first, second].map(|seen| Some(seen.filter(same_shape)?.stretched_to(window)));
    // The later one: more of the game was there.
    second.filter(|second| first.is_some_and(|first| farthest(&first, second) <= APART))
}

/// The edge that moved most.
fn farthest(a: &Rect, b: &Rect) -> u32 {
    let moved = [a.x.abs_diff(b.x), a.y.abs_diff(b.y), a.w.abs_diff(b.w), a.h.abs_diff(b.h)];
    moved.into_iter().max().unwrap_or(0)
}

pub fn is_plausible(seen: &Rect, window: Size) -> bool {
    let share = f64::from(seen.w) * f64::from(seen.h) / (f64::from(window.w) * f64::from(window.h));
    let off = |start: i32, length: u32, whole: u32| {
        (2 * i64::from(start) + i64::from(length) - i64::from(whole)).abs() > i64::from(OFF_CENTRE)
    };
    SHARE.contains(&share) && !off(seen.x, seen.w, window.w) && !off(seen.y, seen.h, window.h)
}

/// `4:3`.
pub fn ratio(w: u32, h: u32) -> String {
    let (mut divisor, mut rest) = (w, h);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    if w == 0 || h == 0 { "0:0".to_owned() } else { format!("{}:{}", w / divisor, h / divisor) }
}

/// The name a correction is kept under. These are on the players' disks.
///
/// A pack with several consoles always says which, `-` when it is not known: its consoles have shapes of
/// their own, and what an old version learned without asking must not be found again.
fn key(shelf: &Shelf, system: &str, console: Option<&str>, announced: &Rect) -> String {
    let ratio = ratio(announced.w, announced.h);
    match console {
        Some(console) => format!("{system}/{console}@{ratio}"),
        None if !shelf.consoles.is_empty() => format!("{system}/-@{ratio}"),
        None => format!("{system}@{ratio}"),
    }
}

pub fn correction(
    app: &App,
    shelf: &Shelf,
    system: &str,
    console: Option<&str>,
    announced: &Rect,
) -> Option<Rect> {
    let corrections = app.bezels.corrections.read();
    Rect::deserialize(corrections.get(&key(shelf, system, console, announced))?).ok()
}

/// `false`: the hole was right. Blocks.
pub fn learn(
    app: &App,
    shelf: &Shelf,
    system: &str,
    console: Option<&str>,
    announced: &Rect,
    seen: Rect,
) -> Result<bool> {
    if farthest(announced, &seen) < WORTH {
        return Ok(false);
    }
    let key = key(shelf, system, console, announced);
    log::info!("{key} draws at {seen:?}, not at {announced:?}: remembered");
    app.bezels.corrections.change(|corrections| {
        corrections.insert(key, json!(seen));
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size { w: 1920, h: 1080 };

    fn at(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    /// A window with one grey rectangle.
    fn window(size: (u32, u32), lit: Rect, colour: u8) -> Picture {
        let is_in = |at: u32, start: i32, length: u32| (start as u32..start as u32 + length).contains(&at);
        let pixel =
            |x, y| if is_in(x, lit.x, lit.w) && is_in(y, lit.y, lit.h) { [0, 0, colour] } else { [18; 3] };
        let rgb = (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| pixel(x, y))).collect();
        Picture { width: size.0, height: size.1, rgb }
    }

    fn hole(rect: Rect) -> Option<Hole> {
        let Rect { x, y, w, h } = rect;
        Some(Hole { x: x as u32, y: y as u32, w, h, frame_w: WINDOW.w, frame_h: WINDOW.h })
    }

    #[test]
    fn the_picture_between_black_bars_is_measured() {
        let seen = lit_part(&window((192, 108), at(24, 0, 144, 108), 19)).unwrap();
        assert_eq!(seen.stretched_to(WINDOW), at(240, 0, 1440, 1080));
        let seen = lit_part(&window((192, 108), at(0, 14, 192, 80), 200)).unwrap();
        assert_eq!(seen.stretched_to(WINDOW), at(0, 140, 1920, 800));
        assert_eq!(lit_part(&window((192, 108), at(0, 0, 192, 108), 18)), None, "all black");
        assert_eq!(lit_part(&Picture { width: 0, height: 0, rgb: Vec::new() }), None);
    }

    // spec 05 R69
    #[test]
    fn a_logo_is_never_taken_for_the_picture() {
        assert!(is_plausible(&at(240, 0, 1440, 1080), WINDOW));
        assert!(!is_plausible(&at(860, 440, 200, 200), WINDOW), "a logo");
        assert!(!is_plausible(&at(0, 0, 1920, 1080), WINDOW), "nothing to correct");
        assert!(!is_plausible(&at(0, 0, 1440, 1080), WINDOW), "against one edge");
        assert!(is_plausible(&at(244, 0, 1440, 1080), WINDOW));
        assert!(!is_plausible(&at(245, 0, 1440, 1080), WINDOW));
    }

    // spec 05 R69
    #[test]
    fn two_pictures_must_agree() {
        let game = at(240, 0, 1440, 1080);
        assert_eq!(agreed(hole(game), hole(at(242, 0, 1436, 1080)), WINDOW), Some(at(242, 0, 1436, 1080)));
        assert_eq!(agreed(hole(game), hole(at(245, 0, 1440, 1080)), WINDOW), None);
        assert_eq!(agreed(None, hole(game), WINDOW), None);
        assert_eq!(agreed(hole(game), None, WINDOW), None);
    }

    #[test]
    fn a_4k_window_teaches_the_same_and_a_16_10_one_nothing() {
        let seen = |frame_w, frame_h| Some(Hole { x: 480, y: 0, w: 2880, h: 2160, frame_w, frame_h });
        assert_eq!(agreed(seen(3840, 2160), seen(3840, 2160), WINDOW), Some(at(240, 0, 1440, 1080)));
        assert_eq!(agreed(seen(3840, 2400), seen(3840, 2400), WINDOW), None);
    }

    #[test]
    fn a_ratio_is_reduced() {
        assert_eq!([ratio(1440, 1080), ratio(1440, 968), ratio(0, 4)], ["4:3", "180:121", "0:0"]);
    }
}
