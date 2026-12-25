//! A finger and an arrow for each player, and which mouse moved. A system has one pointer for everybody, and
//! a program gives a whole drag to the window it began in: two players need two touch screens.

use std::time::Duration;

use crate::{Place, Result};

/// What one mouse did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseEvent {
    pub mouse: u64,
    pub dx: i32,
    pub dy: i32,
    /// `None`: neither pressed nor let go.
    pub left: Option<bool>,
    pub is_unplugged: bool,
}

pub trait Stylus: Send + Sync {
    /// `screen`: the one the fingers touch.
    fn open(&self, screen: Place) -> Result<Box<dyn StylusDesk>>;
}

/// Used by one thread. Dropped, or its process dead, the mice are given back and every arrow is gone.
pub trait StylusDesk {
    /// What the mice did, whoever has them. Waits for it, `limit` at most. Windows: call it often, for the
    /// mice that are held go through this thread.
    fn mice(&mut self, limit: Duration) -> Result<Vec<MouseEvent>>;
    /// Takes the mice away from every program, or gives them back.
    fn hold_mice(&mut self, is_held: bool) -> Result<()>;
    /// The finger of this player: down there, or moved there. Repeat it to hold it still. `None`: lifted.
    fn touch(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()>;
    /// The arrow of this player, its tip there. A touch goes through it. `None`: hidden.
    fn arrow(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()>;
}
