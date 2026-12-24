//! The windows of the TV's display, as the window manager lists them.

use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        res::{self, ClientIdMask, ClientIdSpec},
        xproto::{self, Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, MapState, Window},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::{Error, Place, Result, is_class_match, linux::desktop_access};

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLOSE_WINDOW,
        _NET_WM_BYPASS_COMPOSITOR,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
    }
}

const REMOVE: u32 = 0;
const ADD: u32 = 1;
/// Who asks: a pager. Window managers obey it without their protection against windows that steal the front.
const AS_A_PAGER: u32 = 2;
const AS_A_PROGRAM: u32 = 1;
/// In units of four bytes: more windows, or a longer name, than any PC shows.
const LONGEST: u32 = 4096;

pub struct Desk {
    pub connection: RustConnection,
    root: Window,
    pub screen: Place,
    atoms: Atoms,
}

impl Desk {
    pub fn open() -> Result<Self> {
        let (connection, number) = desktop_access::connect()?;
        let screen = connection.setup().roots.get(number).ok_or(Error::Unavailable)?;
        let root = screen.root;
        let atoms = Atoms::new(&connection).map_err(Error::other)?.reply().map_err(Error::other)?;
        // Not the size of the first answer: the TV may have changed it since the display started.
        let size = connection.get_geometry(root).map_err(Error::other)?.reply().map_err(Error::other)?;
        let screen = Place { left: 0, top: 0, right: size.width.into(), bottom: size.height.into() };
        Ok(Self { connection, root, screen, atoms })
    }

    fn numbers(&self, window: Window, property: Atom) -> Option<Vec<u32>> {
        let asked = self.connection.get_property(false, window, property, AtomEnum::ANY, 0, LONGEST).ok()?;
        Some(asked.reply().ok()?.value32()?.collect())
    }

    fn text(&self, window: Window, property: Atom) -> Option<Vec<u8>> {
        let asked = self.connection.get_property(false, window, property, AtomEnum::ANY, 0, LONGEST).ok()?;
        Some(asked.reply().ok()?.value).filter(|text| !text.is_empty())
    }

    /// Every window, the one on top last.
    pub fn windows(&self) -> Result<Vec<Window>> {
        self.connection.sync().map_err(Error::other)?;
        let list = |property| self.numbers(self.root, property).filter(|list| !list.is_empty());
        Ok(list(self.atoms._NET_CLIENT_LIST_STACKING)
            .or_else(|| list(self.atoms._NET_CLIENT_LIST))
            .unwrap_or_default())
    }

    /// The process behind the window's connection. A Flatpak app writes in `_NET_WM_PID` the number it has
    /// inside its sandbox, so that comes second.
    pub fn process_of(&self, window: Window) -> Option<u32> {
        let wanted = [ClientIdSpec { client: window, mask: ClientIdMask::LOCAL_CLIENT_PID }];
        let answer =
            res::query_client_ids(&self.connection, &wanted).ok().and_then(|asked| asked.reply().ok());
        let ids = answer.into_iter().flat_map(|answer| answer.ids);
        let mut pids = ids
            .filter(|id| id.spec.mask.contains(ClientIdMask::LOCAL_CLIENT_PID))
            .filter_map(|id| id.value.first().copied().filter(|pid| *pid != 0));
        pids.next().or_else(|| self.numbers(window, self.atoms._NET_WM_PID)?.first().copied())
    }

    /// Whether the window's class fits one of the patterns. A class is two names.
    pub fn is_of_class<T: AsRef<str>>(&self, window: Window, patterns: &[T]) -> bool {
        let Some(class) = self.text(window, AtomEnum::WM_CLASS.into()) else { return false };
        class.split(|byte| *byte == 0).filter(|name| !name.is_empty()).any(|name| {
            let name = String::from_utf8_lossy(name);
            patterns.iter().any(|pattern| is_class_match(pattern.as_ref(), &name))
        })
    }

    pub fn title(&self, window: Window) -> Option<String> {
        let title = self
            .text(window, self.atoms._NET_WM_NAME)
            .or_else(|| self.text(window, AtomEnum::WM_NAME.into()))?;
        Some(String::from_utf8_lossy(&title).into_owned())
    }

    /// Where the window is on the screen. `None`: gone, or not shown.
    pub fn place(&self, window: Window) -> Option<Place> {
        let shown = self.connection.get_window_attributes(window).ok()?.reply().ok()?.map_state;
        let size = self.connection.get_geometry(window).ok()?.reply().ok()?;
        let at = self.connection.translate_coordinates(window, self.root, 0, 0).ok()?.reply().ok()?;
        let (left, top) = (i32::from(at.dst_x), i32::from(at.dst_y));
        (shown == MapState::VIEWABLE).then(|| Place {
            left,
            top,
            right: left + i32::from(size.width),
            bottom: top + i32::from(size.height),
        })
    }

    #[cfg(test)]
    pub fn active(&self) -> Option<Window> {
        self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)?.first().copied()
    }

    pub fn is_fullscreen(&self, window: Window) -> bool {
        let states = self.numbers(window, self.atoms._NET_WM_STATE).unwrap_or_default();
        states.contains(&self.atoms._NET_WM_STATE_FULLSCREEN)
    }

    /// SDL asks it: what other windows hide of this one then reads back black.
    pub fn is_bypassing_compositor(&self, window: Window) -> bool {
        self.numbers(window, self.atoms._NET_WM_BYPASS_COMPOSITOR)
            .is_some_and(|value| value.first() == Some(&1))
    }

    /// Always through the window manager, which works on a frozen program too. Writing the property instead
    /// would make the two disagree for ever.
    fn tell(&self, window: Window, what: Atom, data: [u32; 5]) -> Result<()> {
        let message = ClientMessageEvent::new(32, window, what, data);
        let listeners = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.connection.send_event(false, self.root, listeners, message).map_err(Error::other)?;
        self.connection.sync().map_err(Error::other)
    }

    pub fn bring_to_front(&self, window: Window) -> Result<()> {
        self.tell(window, self.atoms._NET_ACTIVE_WINDOW, [AS_A_PAGER, x11rb::CURRENT_TIME, 0, 0, 0])
    }

    pub fn ask_fullscreen(&self, window: Window, is_wanted: bool) -> Result<()> {
        let change = if is_wanted { ADD } else { REMOVE };
        let state = self.atoms._NET_WM_STATE_FULLSCREEN;
        self.tell(window, self.atoms._NET_WM_STATE, [change, state, 0, AS_A_PROGRAM, 0])
    }

    pub fn ask_to_close(&self, window: Window) -> Result<()> {
        self.tell(window, self.atoms._NET_CLOSE_WINDOW, [x11rb::CURRENT_TIME, AS_A_PAGER, 0, 0, 0])
    }

    pub fn move_pointer(&self, x: i32, y: i32) -> Result<()> {
        let (x, y) = (i16::try_from(x).unwrap_or(i16::MAX), i16::try_from(y).unwrap_or(i16::MAX));
        xproto::warp_pointer(&self.connection, x11rb::NONE, self.root, 0, 0, 0, 0, x, y)
            .map_err(Error::other)?;
        self.connection.sync().map_err(Error::other)
    }

    /// The masks of the three colours in the pixels of a visual.
    pub fn colours(&self, visual: u32) -> Option<[u32; 3]> {
        let depths = self.connection.setup().roots.iter().flat_map(|screen| &screen.allowed_depths);
        let found = depths.flat_map(|depth| &depth.visuals).find(|one| one.visual_id == visual)?;
        Some([found.red_mask, found.green_mask, found.blue_mask])
    }

    pub fn can_redirect(&self) -> bool {
        let name = x11rb::protocol::composite::X11_EXTENSION_NAME;
        self.connection.extension_information(name).is_ok_and(|found| found.is_some())
    }
}
