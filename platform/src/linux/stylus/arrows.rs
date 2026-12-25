//! One arrow per player: a small window in the shape of one, that takes no touch. Extra pointers of X crash
//! window managers; a window is something every program copes with, and it goes with our connection.

use std::{collections::BTreeMap, time::Instant};

use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT,
    connection::Connection,
    protocol::{
        shape::{self, SK, SO},
        xproto::{
            ChangeGCAux, ChangeWindowAttributesAux, ClipOrdering, ConfigureWindowAux, ConnectionExt as _,
            CoordMode, CreateGCAux, CreateWindowAux, Drawable, Gcontext, Point, PolyShape, Rectangle,
            StackMode, Window, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

use crate::{Error, Result, linux::game_windows::desk::Desk};

/// The usual arrow, its tip in the corner, drawn twice as large as on a desk: it is seen from a sofa.
const SCALE: i16 = 2;
const EDGE: [(i16, i16); 7] = [(0, 0), (0, 21), (5, 16), (9, 24), (12, 23), (8, 15), (15, 15)];
const INSIDE: [(i16, i16); 7] = [(1, 2), (1, 18), (5, 14), (9, 22), (11, 21), (7, 14), (12, 14)];
const SIZE: (u16, u16) = (32, 50);
const WHITE: u32 = 0xff_ffff;
/// The game may come above it.
const RAISE_EVERY: u64 = 1;

pub struct Arrows {
    desk: Desk,
    windows: BTreeMap<usize, (Window, Instant)>,
}

impl Arrows {
    pub fn open() -> Result<Self> {
        Ok(Self { desk: Desk::open()?, windows: BTreeMap::new() })
    }

    pub fn put(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        let c = &self.desk.connection;
        let Some((x, y)) = at else {
            if let Some((window, _)) = self.windows.remove(&player) {
                c.destroy_window(window).map_err(Error::other)?;
            }
            return c.sync().map_err(Error::other);
        };
        let mut place = ConfigureWindowAux::new().x(x).y(y);
        match self.windows.get_mut(&player) {
            Some((window, raised)) => {
                if raised.elapsed().as_secs() >= RAISE_EVERY {
                    *raised = Instant::now();
                    place = place.stack_mode(StackMode::ABOVE);
                }
                c.configure_window(*window, &place).map_err(Error::other)?;
            }
            None => {
                let window = make(&self.desk, x, y)?;
                self.windows.insert(player, (window, Instant::now()));
            }
        }
        c.sync().map_err(Error::other)
    }
}

fn make(desk: &Desk, x: i32, y: i32) -> Result<Window> {
    let c = &desk.connection;
    let new = || c.generate_id().map_err(Error::other);
    let (window, mask, art, of_mask, of_art) = (new()?, new()?, new()?, new()?, new()?);
    let small = |value: i32| i16::try_from(value).unwrap_or(0);
    // Not for the window manager: it would give it a frame and the front.
    let how = CreateWindowAux::new().override_redirect(1);
    let (x, y, class) = (small(x), small(y), WindowClass::INPUT_OUTPUT);
    c.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        desk.root,
        x,
        y,
        SIZE.0,
        SIZE.1,
        0,
        class,
        COPY_FROM_PARENT,
        &how,
    )
    .map_err(Error::other)?;
    let depth = c.get_geometry(desk.root).map_err(Error::other)?.reply().map_err(Error::other)?.depth;
    for (picture, depth, gc) in [(mask, 1, of_mask), (art, depth, of_art)] {
        c.create_pixmap(depth, picture, window, SIZE.0, SIZE.1).map_err(Error::other)?;
        c.create_gc(gc, picture, &CreateGCAux::new().foreground(0)).map_err(Error::other)?;
        let all = Rectangle { x: 0, y: 0, width: SIZE.0, height: SIZE.1 };
        c.poly_fill_rectangle(picture, gc, &[all]).map_err(Error::other)?;
    }
    fill(desk, mask, of_mask, 1, &EDGE)?;
    fill(desk, art, of_art, WHITE, &INSIDE)?;
    shape::mask(c, SO::SET, SK::BOUNDING, window, 0, 0, mask).map_err(Error::other)?;
    // No place in it takes a touch: they go to the game below.
    shape::rectangles(c, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, window, 0, 0, &[])
        .map_err(Error::other)?;
    let painted = ChangeWindowAttributesAux::new().background_pixmap(art);
    c.change_window_attributes(window, &painted).map_err(Error::other)?;
    for gc in [of_mask, of_art] {
        c.free_gc(gc).map_err(Error::other)?;
    }
    for picture in [mask, art] {
        c.free_pixmap(picture).map_err(Error::other)?;
    }
    c.map_window(window).map_err(Error::other)?;
    Ok(window)
}

fn fill(desk: &Desk, on: Drawable, gc: Gcontext, colour: u32, shape: &[(i16, i16)]) -> Result<()> {
    let c = &desk.connection;
    let points: Vec<_> = shape.iter().map(|(x, y)| Point { x: x * SCALE, y: y * SCALE }).collect();
    let colour = ChangeGCAux::new().foreground(colour);
    c.change_gc(gc, &colour).map_err(Error::other)?;
    c.fill_poly(on, gc, PolyShape::COMPLEX, CoordMode::ORIGIN, &points).map_err(Error::other)?;
    Ok(())
}
