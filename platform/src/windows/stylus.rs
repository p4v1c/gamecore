//! Windows: mice through Raw Input and a hook that keeps them off the pointer, one synthetic touch device per
//! player, arrows as small windows. All of it goes with this process: a crash gives the mice back.

mod arrows;
mod mice;

use std::{collections::BTreeMap, time::Duration};

use windows::Win32::{
    Foundation::POINT,
    UI::{
        Controls::{
            CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
            POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
        },
        Input::Pointer::{
            InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
            POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS, POINTER_INFO, POINTER_TOUCH_INFO,
        },
        WindowsAndMessaging::PT_TOUCH,
    },
};

use super::game_windows::window::RealPixels;
use crate::{Error, MouseEvent, Place, Result, Stylus, StylusDesk};
use arrows::Arrows;
use mice::Mice;

#[derive(Default)]
pub struct WindowsStylus;

impl Stylus for WindowsStylus {
    fn open(&self, screen: Place) -> Result<Box<dyn StylusDesk>> {
        let real = RealPixels::new();
        let mice = Mice::open(screen)?;
        Ok(Box::new(WindowsDesk {
            screen,
            fingers: BTreeMap::new(),
            arrows: Arrows::default(),
            mice,
            _real: real,
        }))
    }
}

struct WindowsDesk {
    screen: Place,
    fingers: BTreeMap<usize, Finger>,
    arrows: Arrows,
    mice: Mice,
    /// For the thread that uses all this.
    _real: RealPixels,
}

impl StylusDesk for WindowsDesk {
    fn mice(&mut self, limit: Duration) -> Result<Vec<MouseEvent>> {
        Ok(self.mice.read(limit))
    }

    fn hold_mice(&mut self, is_held: bool) -> Result<()> {
        self.mice.hold(is_held)
    }

    fn touch(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        match (at, self.fingers.get_mut(&player)) {
            (Some(at), Some(finger)) => finger.press(at, self.screen),
            (Some(at), None) => {
                let mut finger = Finger::new()?;
                let done = finger.press(at, self.screen);
                self.fingers.insert(player, finger);
                done
            }
            (None, Some(finger)) => finger.lift(),
            (None, None) => Ok(()),
        }
    }

    fn arrow(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        self.arrows.put(player, at)
    }
}

/// A device of its own: on a shared one, a PC that stalls for a moment loses the touch of every player.
struct Finger {
    device: HSYNTHETICPOINTERDEVICE,
    /// Where it is down.
    at: Option<(i32, i32)>,
}

impl Finger {
    fn new() -> Result<Self> {
        // SAFETY: a plain call.
        let device = unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 1, POINTER_FEEDBACK_NONE) };
        Ok(Self { device: device.map_err(Error::other)?, at: None })
    }

    fn press(&mut self, at: (i32, i32), screen: Place) -> Result<()> {
        let is_down = self.at.replace(at).is_some();
        // Also what holds a finger that is still: Windows lifts one it hears nothing from. Lifted all the
        // same, on a PC that stalled, it goes down again.
        if is_down && self.send(POINTER_FLAG_UPDATE | IN_CONTACT, at).is_ok() {
            return Ok(());
        }
        self.send(POINTER_FLAG_DOWN | IN_CONTACT, away_from_edges(at, screen))?;
        self.send(POINTER_FLAG_UPDATE | IN_CONTACT, at)
    }

    fn lift(&mut self) -> Result<()> {
        self.at.take().map_or(Ok(()), |at| self.send(POINTER_FLAG_UP, at))
    }

    fn send(&self, flags: POINTER_FLAGS, (x, y): (i32, i32)) -> Result<()> {
        let pointer = POINTER_INFO {
            pointerType: PT_TOUCH,
            pointerFlags: flags,
            ptPixelLocation: POINT { x, y },
            ..POINTER_INFO::default()
        };
        let touch = POINTER_TOUCH_INFO { pointerInfo: pointer, ..POINTER_TOUCH_INFO::default() };
        let contact =
            POINTER_TYPE_INFO { r#type: PT_TOUCH, Anonymous: POINTER_TYPE_INFO_0 { touchInfo: touch } };
        // SAFETY: one contact of the type that is said, on a device of ours.
        unsafe { InjectSyntheticPointerInput(self.device, &[contact]) }.map_err(Error::other)
    }
}

impl Drop for Finger {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and used no more.
        unsafe { DestroySyntheticPointerDevice(self.device) };
    }
}

const IN_CONTACT: POINTER_FLAGS = POINTER_FLAGS(POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0);

/// Windows keeps a touch that begins near an edge of the screen for its own panels, some 20 pixels at 100 %
/// and more on a scaled screen, and the game sees nothing. It lands further in, then goes where it should.
fn away_from_edges((x, y): (i32, i32), screen: Place) -> (i32, i32) {
    let margin = (screen.bottom - screen.top) / 12;
    let inside = |at: i32, from: i32, to: i32| at.min(to - margin).max(from + margin);
    (inside(x, screen.left, screen.right), inside(y, screen.top, screen.bottom))
}
