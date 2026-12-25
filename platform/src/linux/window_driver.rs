//! Linux: windows through X11, menus through the accessibility bus.

mod menus;

use std::{thread, time::Duration};

use x11rb::{
    connection::Connection,
    protocol::xproto::{
        self, ConfigureWindowAux, ConnectionExt as _, EventMask, InputFocus, KeyButMask, KeyPressEvent,
        PropMode, Window,
    },
    wrapper::ConnectionExt as _,
};

use super::game_windows::desk::Desk;
use crate::{DrivenWindow, Error, Place, Result, Wanted, WindowDriver};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _MOTIF_WM_HINTS,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
    }
}

const F11: u32 = 0xffc8;
/// Qt drops the keys of a window that is not active, and the window manager needs a moment.
const BECOMES_ACTIVE: Duration = Duration::from_millis(150);
/// `_MOTIF_WM_HINTS`: only the decorations are said, and there are none.
const NO_DECORATIONS: [u32; 5] = [2, 0, 0, 0, 0];
const REMOVE: u32 = 0;
const AS_A_PROGRAM: u32 = 1;

#[derive(Default)]
pub struct LinuxWindowDriver;

fn x(window: u64) -> Result<Window> {
    Window::try_from(window).map_err(Error::other)
}

impl WindowDriver for LinuxWindowDriver {
    fn screen(&self) -> Result<Place> {
        Ok(Desk::open()?.screen)
    }

    fn windows(&self, _process: u32) -> Result<Vec<DrivenWindow>> {
        let desk = Desk::open()?;
        let shown = desk.windows()?.into_iter().filter(|window| desk.place(*window).is_some());
        Ok(shown
            .filter_map(|window| Some(DrivenWindow { id: window.into(), title: desk.title(window)? }))
            .collect())
    }

    fn in_front(&self) -> Result<Option<u64>> {
        Ok(Desk::open()?.active().filter(|window| *window != 0).map(u64::from))
    }

    fn bring_to_front(&self, window: u64) -> Result<()> {
        Desk::open()?.bring_to_front(x(window)?)
    }

    fn place(&self, window: u64, at: Place) -> Result<()> {
        let (desk, window) = (Desk::open()?, x(window)?);
        let c = &desk.connection;
        let atoms = Atoms::new(c).map_err(Error::other)?.reply().map_err(Error::other)?;
        // A maximised window keeps its size whatever is asked.
        let states = [
            [atoms._NET_WM_STATE_FULLSCREEN, 0],
            [atoms._NET_WM_STATE_MAXIMIZED_VERT, atoms._NET_WM_STATE_MAXIMIZED_HORZ],
        ];
        for [first, second] in states {
            desk.tell(window, atoms._NET_WM_STATE, [REMOVE, first, second, AS_A_PROGRAM, 0])?;
        }
        let hints = atoms._MOTIF_WM_HINTS;
        c.change_property32(PropMode::REPLACE, window, hints, hints, &NO_DECORATIONS)
            .map_err(Error::other)?;
        let size = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(1).max(1);
        let place = ConfigureWindowAux::new()
            .x(at.left)
            .y(at.top)
            .width(size(at.left, at.right))
            .height(size(at.top, at.bottom));
        c.configure_window(window, &place).map_err(Error::other)?;
        c.sync().map_err(Error::other)
    }

    fn show(&self, window: u64, is_shown: bool) -> Result<()> {
        let (desk, window) = (Desk::open()?, x(window)?);
        let c = &desk.connection;
        let asked = if is_shown { c.map_window(window) } else { c.unmap_window(window) };
        asked.map_err(Error::other)?;
        c.sync().map_err(Error::other)
    }

    fn is_fullscreen(&self, window: u64) -> Result<bool> {
        Ok(Desk::open()?.is_fullscreen(x(window)?))
    }

    fn hold_f11(&self, window: u64, is_down: bool) -> Result<()> {
        let (desk, window) = (Desk::open()?, x(window)?);
        let c = &desk.connection;
        if is_down {
            desk.bring_to_front(window)?;
            let now = x11rb::CURRENT_TIME;
            c.set_input_focus(InputFocus::PARENT, window, now).map_err(Error::other)?;
            c.sync().map_err(Error::other)?;
            thread::sleep(BECOMES_ACTIVE);
        }
        let kind = if is_down { xproto::KEY_PRESS_EVENT } else { xproto::KEY_RELEASE_EVENT };
        let key = KeyPressEvent {
            response_type: kind,
            detail: keycode(&desk, F11)?,
            sequence: 0,
            time: x11rb::CURRENT_TIME,
            root: desk.root,
            event: window,
            child: x11rb::NONE,
            root_x: 0,
            root_y: 0,
            event_x: 0,
            event_y: 0,
            state: KeyButMask::default(),
            same_screen: true,
        };
        let listeners = EventMask::KEY_PRESS | EventMask::KEY_RELEASE;
        c.send_event(true, window, listeners, key).map_err(Error::other)?;
        c.sync().map_err(Error::other)
    }

    fn press_menu(&self, _window: u64, title: Wanted<'_>, path: &[Wanted<'_>]) -> Result<()> {
        menus::press(title, path)
    }
}

/// The key that gives this symbol on this keyboard.
fn keycode(desk: &Desk, symbol: u32) -> Result<u8> {
    let setup = desk.connection.setup();
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let asked = desk.connection.get_keyboard_mapping(first, last - first + 1).map_err(Error::other)?;
    let map = asked.reply().map_err(Error::other)?;
    let each = usize::from(map.keysyms_per_keycode).max(1);
    let at = map.keysyms.chunks(each).position(|symbols| symbols.contains(&symbol));
    at.and_then(|at| u8::try_from(at).ok()?.checked_add(first))
        .ok_or_else(|| Error::other("this keyboard has no F11"))
}
