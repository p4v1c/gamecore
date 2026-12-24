//! An SDL2 with one pad, for the tests of the reader. A controller keeps the mapping it was opened with until
//! it is closed as often as it was opened: the least a real SDL does with a new mapping.

use std::{cell::Cell, ptr};

use super::{Bind, Controller, EventBytes, Guid, Joystick, Library, Result, Sdl2, c_char, c_int, c_void};

/// Its number.
pub const PAD: i32 = 0;

static JOYSTICK: Joystick = Joystick([]);
static CONTROLLER: Controller = Controller([]);

// Of this thread: each test has a pad of its own.
thread_local! {
    /// The guide button of the present mapping.
    static MAPPED: Cell<c_int> = const { Cell::new(0) };
    static OPENED_WITH: Cell<c_int> = const { Cell::new(0) };
    static HANDLES: Cell<u32> = const { Cell::new(0) };
}

pub fn map_guide_to(button: c_int) {
    MAPPED.set(button);
}

/// Controllers opened and not closed.
pub fn handles() -> u32 {
    HANDLES.get()
}

extern "C" fn zero(_: c_int) -> c_int {
    0
}
extern "C" fn one(_: c_int) -> c_int {
    1
}
extern "C" fn id(_: c_int) -> u16 {
    1
}
extern "C" fn no_text(_: &Joystick) -> *const c_char {
    ptr::null()
}
extern "C" fn count_of(_: &Joystick) -> c_int {
    12
}

extern "C" fn set_hint(_: *const c_char, _: *const c_char) -> c_int {
    1
}
extern "C" fn init(_: u32) -> c_int {
    0
}
extern "C" fn quit() {}
extern "C" fn error() -> *const c_char {
    ptr::null()
}
extern "C" fn poll_event(_: &mut EventBytes) -> c_int {
    0
}
extern "C" fn rw_from_file(_: *const c_char, _: *const c_char) -> *mut c_void {
    ptr::dangling_mut()
}
extern "C" fn add_mappings(_: *mut c_void, _: c_int) -> c_int {
    1
}
extern "C" fn count() -> c_int {
    1
}
extern "C" fn guid_at(_: c_int) -> Guid {
    Guid([0; 16])
}
extern "C" fn mapping_at(_: c_int) -> *const c_char {
    ptr::null()
}
extern "C" fn open_joystick(_: c_int) -> Option<&'static Joystick> {
    Some(&JOYSTICK)
}
extern "C" fn close_joystick(_: *const Joystick) {}
extern "C" fn rest(_: &Joystick, _: c_int, _: &mut i16) -> c_int {
    1
}
extern "C" fn open_controller(_: c_int) -> Option<&'static Controller> {
    if HANDLES.get() == 0 {
        OPENED_WITH.set(MAPPED.get());
    }
    HANDLES.set(HANDLES.get() + 1);
    Some(&CONTROLLER)
}
extern "C" fn close_controller(_: *const Controller) {
    HANDLES.set(HANDLES.get() - 1);
}
extern "C" fn has_button(_: &Controller, _: c_int) -> c_int {
    1
}
extern "C" fn bind_of(_: &Controller, _: c_int) -> Bind {
    Bind { kind: 1, value: OPENED_WITH.get(), _hat_mask: 0 }
}

pub fn sdl2() -> Result<Sdl2> {
    #[cfg(unix)]
    let this = libloading::os::unix::Library::this();
    #[cfg(windows)]
    let this = libloading::os::windows::Library::this().map_err(crate::Error::other)?;
    Ok(Sdl2 {
        set_hint,
        init,
        quit,
        error,
        poll_event,
        rw_from_file,
        add_mappings,
        count,
        is_controller: one,
        id_at: zero,
        guid_at,
        vendor_at: id,
        product_at: id,
        mapping_at,
        open_joystick,
        close_joystick,
        name: no_text,
        serial: no_text,
        kind: count_of,
        player_index: count_of,
        buttons: count_of,
        axes: count_of,
        hats: count_of,
        rest,
        power: count_of,
        open_controller,
        close_controller,
        has_button,
        bind_of,
        _library: Library::from(this),
    })
}
