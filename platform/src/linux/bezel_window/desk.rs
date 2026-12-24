//! The windows of the display, asked of X11.

use std::{fs, thread, time::Duration};

use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        composite::{self, Redirect},
        randr,
        res::{self, ClientIdMask, ClientIdSpec},
        xproto::{
            Atom, AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
            ImageFormat, PropMode, Window,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::Desk;
use crate::{Error, Picture, Rect, Result, is_class_match};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
    }
}

/// In units of four bytes: more windows, or a longer name, than any PC shows.
const LONGEST: u32 = 4096;
/// `_MOTIF_WM_HINTS`: only the decorations are said, and there are none.
const NO_DECORATIONS: [u32; 5] = [2, 0, 0, 0, 0];
const AS_A_PROGRAM: u32 = 1;

pub struct X11Desk {
    connection: RustConnection,
    root: Window,
    atoms: Atoms,
}

impl X11Desk {
    pub fn open() -> Result<Self> {
        // ponytail: `desktop_access::connect()` once `launch` is merged: a system service has no DISPLAY.
        let (connection, number) = x11rb::connect(None).map_err(Error::other)?;
        let root = connection.setup().roots.get(number).ok_or(Error::Unavailable)?.root;
        let atoms = Atoms::new(&connection).map_err(Error::other)?.reply().map_err(Error::other)?;
        Ok(Self { connection, root, atoms })
    }

    #[cfg(test)]
    pub fn connection(&self) -> &RustConnection {
        &self.connection
    }

    /// `None`: the window or its property is not there.
    fn numbers(&self, window: Window, property: Atom) -> Result<Option<Vec<u32>>> {
        let asked = self.connection.get_property(false, window, property, AtomEnum::ANY, 0, LONGEST);
        let found = if_there(asked.map_err(Error::other)?.reply())?;
        Ok(found.and_then(|found| Some(found.value32()?.collect())))
    }

    /// Two names, or none.
    fn class_of(&self, window: Window) -> Result<Vec<String>> {
        let class = AtomEnum::WM_CLASS;
        let asked = self.connection.get_property(false, window, class, AtomEnum::ANY, 0, LONGEST);
        let text = if_there(asked.map_err(Error::other)?.reply())?.map(|found| found.value);
        let text = text.unwrap_or_default();
        let names = text.split(|byte| *byte == 0).filter(|name| !name.is_empty());
        Ok(names.map(|name| String::from_utf8_lossy(name).into_owned()).collect())
    }

    fn is_of_class(&self, window: Window, classes: &[String]) -> Result<bool> {
        let names = self.class_of(window)?;
        Ok(names.iter().any(|name| classes.iter().any(|pattern| is_class_match(pattern, name))))
    }

    fn is_dialog(&self, window: Window) -> Result<bool> {
        Ok(self.numbers(window, AtomEnum::WM_TRANSIENT_FOR.into())?.is_some_and(|owner| !owner.is_empty()))
    }

    /// Nothing mapped yet is an empty list, never a reason to walk through every X window: the inner parts of
    /// an emulator would each count as a game.
    fn windows(&self) -> Result<Vec<Window>> {
        Ok(self.numbers(self.root, self.atoms._NET_CLIENT_LIST)?.unwrap_or_default())
    }

    /// The process behind the window's connection. A Flatpak writes the number it has inside its sandbox in
    /// `_NET_WM_PID`, so that comes second.
    fn process_of(&self, window: Window) -> Option<u32> {
        let mask = ClientIdMask::LOCAL_CLIENT_PID;
        let answer = res::query_client_ids(&self.connection, &[ClientIdSpec { client: window, mask }]);
        let ids = answer.ok().and_then(|asked| asked.reply().ok()).map(|answer| answer.ids);
        let known = ids.into_iter().flatten().filter(|id| id.spec.mask.contains(mask));
        known
            .filter_map(|id| id.value.first().copied())
            .find(|pid| *pid != 0)
            .or_else(|| self.numbers(window, self.atoms._NET_WM_PID).ok()??.first().copied())
    }

    /// Through the window manager. Writing the property instead clears every state at once, and the window
    /// manager then ignores what is asked later.
    fn set_fullscreen(&self, window: Window, is_wanted: bool) -> Result<()> {
        let data = [u32::from(is_wanted), self.atoms._NET_WM_STATE_FULLSCREEN, 0, AS_A_PROGRAM, 0];
        let message = ClientMessageEvent::new(32, window, self.atoms._NET_WM_STATE, data);
        let listeners = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.connection.send_event(false, self.root, listeners, message).map_err(Error::other)?;
        self.connection.sync().map_err(Error::other)
    }

    /// The masks of the three colours in the pixels of a visual.
    fn colours(&self, visual: u32) -> Option<[u32; 3]> {
        let depths = self.connection.setup().roots.iter().flat_map(|screen| &screen.allowed_depths);
        let found = depths.flat_map(|depth| &depth.visuals).find(|one| one.visual_id == visual)?;
        Some([found.red_mask, found.green_mask, found.blue_mask])
    }
}

/// A window that is gone is an answer; a display that is gone is a fault.
fn if_there<T>(reply: std::result::Result<T, ReplyError>) -> Result<Option<T>> {
    match reply {
        Ok(reply) => Ok(Some(reply)),
        Err(ReplyError::X11Error(_)) => Ok(None),
        Err(ReplyError::ConnectionError(error)) => Err(Error::other(error)),
    }
}

fn is_frozen(pid: u32) -> bool {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('T'))
}

impl Desk for X11Desk {
    fn windows_of(&self, classes: &[String]) -> Result<Vec<u32>> {
        let mut found = Vec::new();
        for window in self.windows()? {
            // Two consoles may be played by one emulator: a suspended game has the class of the one in front.
            let is_suspended = || self.process_of(window).is_some_and(is_frozen);
            if self.is_of_class(window, classes)? && !self.is_dialog(window)? && !is_suspended() {
                found.push(window);
            }
        }
        Ok(found)
    }

    fn classes_shown(&self) -> Vec<String> {
        let windows = self.windows().unwrap_or_default();
        windows.into_iter().flat_map(|window| self.class_of(window).unwrap_or_default()).collect()
    }

    /// While a native Wayland window is active, KWin names a helper of its own, without a class.
    fn is_active(&self, classes: &[String]) -> Result<bool> {
        let active = self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)?;
        match active.and_then(|active| active.first().copied()) {
            None | Some(0) => Ok(false),
            Some(window) => self.is_of_class(window, classes),
        }
    }

    fn place(&self, window: u32) -> Result<Option<Rect>> {
        let size = self.connection.get_geometry(window).map_err(Error::other)?;
        let at = self.connection.translate_coordinates(window, self.root, 0, 0).map_err(Error::other)?;
        let (Some(size), Some(at)) = (if_there(size.reply())?, if_there(at.reply())?) else {
            return Ok(None);
        };
        let (x, y) = (at.dst_x.into(), at.dst_y.into());
        Ok(Some(Rect { x, y, w: size.width.into(), h: size.height.into() }))
    }

    /// The first screen of the PC, where the bezel is too: the root is the sum of them all.
    fn screen(&self) -> Result<Rect> {
        let asked = randr::get_monitors(&self.connection, self.root, true).map_err(Error::other)?;
        let monitors = if_there(asked.reply())?.map(|found| found.monitors).unwrap_or_default();
        if let Some(one) = monitors.iter().find(|one| one.primary).or(monitors.first()) {
            let (x, y) = (one.x.into(), one.y.into());
            return Ok(Rect { x, y, w: one.width.into(), h: one.height.into() });
        }
        self.place(self.root)?.ok_or(Error::Unavailable)
    }

    fn put(&self, window: u32, at: Rect) -> Result<()> {
        self.set_fullscreen(window, false)?;
        let hints = self.atoms._MOTIF_WM_HINTS;
        let place = ConfigureWindowAux::new().x(at.x).y(at.y).width(at.w).height(at.h);
        self.connection
            .change_property32(PropMode::REPLACE, window, hints, hints, &NO_DECORATIONS)
            .map_err(Error::other)?;
        self.connection.configure_window(window, &place).map_err(Error::other)?;
        self.connection.sync().map_err(Error::other)
    }

    fn ask_fullscreen(&self, window: u32) -> Result<()> {
        self.set_fullscreen(window, true)
    }

    /// Undone when the connection closes, with the watch.
    fn uncover(&self, window: u32) -> Result<()> {
        // The version must be asked before anything else of this extension.
        composite::query_version(&self.connection, 0, 4)
            .map_err(Error::other)?
            .reply()
            .map_err(Error::other)?;
        let asked = composite::redirect_window(&self.connection, window, Redirect::AUTOMATIC);
        asked.map_err(Error::other)?.check().map_err(Error::other)
    }

    fn picture(&self, window: u32) -> Result<Picture> {
        let size = self.connection.get_geometry(window).map_err(Error::other)?;
        let size = size.reply().map_err(Error::other)?;
        let format = ImageFormat::Z_PIXMAP;
        let image = self.connection.get_image(format, window, 0, 0, size.width, size.height, u32::MAX);
        let image = image.map_err(Error::other)?.reply().map_err(Error::other)?;
        // Four bytes a pixel, as every display of these last twenty years. Others are not read.
        let masks = self.colours(image.visual).filter(|_| image.depth >= 24).ok_or(Error::Unavailable)?;
        let (pixels, _) = image.data.as_chunks::<4>();
        Ok(Picture {
            width: size.width.into(),
            height: size.height.into(),
            rgb: pixels.iter().flat_map(|pixel| colours_of(u32::from_le_bytes(*pixel), masks)).collect(),
        })
    }

    fn wait(&self, time: Duration) {
        thread::sleep(time);
    }
}

fn colours_of(pixel: u32, masks: [u32; 3]) -> [u8; 3] {
    masks.map(|mask| {
        let shift = mask.trailing_zeros();
        let (value, most) = (u64::from(pixel & mask) >> shift, u64::from(mask) >> shift);
        u8::try_from(value * 255 / most.max(1)).unwrap_or(u8::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::colours_of;

    #[test]
    fn colours_are_read_through_their_masks() {
        assert_eq!(colours_of(0x0011_2233, [0xff_0000, 0xff00, 0xff]), [0x11, 0x22, 0x33]);
        assert_eq!(colours_of(1023 << 20, [1023 << 20, 1023 << 10, 1023]), [255, 0, 0]);
    }
}
