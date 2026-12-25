//! The functions GameCore uses of SDL2 and SDL3, found in a library at run time: nothing to install to
//! build, and the probe opens whatever file an emulator ships.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    path::Path,
};

use libloading::Library;

use crate::{Error, Result};

#[cfg(all(test, feature = "fake"))]
pub mod invented;

/// `SDL_JoystickGUID` and `SDL_GUID`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub fn to_hex(self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// `SDL_GameControllerButtonBind`. The union is two integers wide; the first is the button.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bind {
    pub kind: c_int,
    pub value: c_int,
    _hat_mask: c_int,
}

/// Held open by SDL. A reference to one is good until it is closed, which is the unsafe part.
#[repr(C)]
pub struct Joystick([u8; 0]);
#[repr(C)]
pub struct Controller([u8; 0]);

/// `SDL_Event` of SDL2 is 56 bytes, in units that give it the alignment it wants. Some room is left.
pub type EventBytes = [u64; 16];

#[cfg(not(windows))]
fn open_library(path: &Path) -> Result<Library> {
    // SAFETY: SDL has no initialiser that runs at loading, and the file is SDL by its caller's word.
    unsafe { Library::new(path) }.map_err(Error::other)
}

/// The SDL of an emulator needs the libraries beside it, and Windows looks for those beside our program.
#[cfg(windows)]
fn open_library(path: &Path) -> Result<Library> {
    use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
    // Windows wants the whole path with this flag.
    let path = std::path::absolute(path)?;
    // SAFETY: as on the other systems.
    let library = unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) };
    library.map(Into::into).map_err(Error::other)
}

/// Declares a table of functions and how to fill it from a library. A function whose arguments cannot be
/// wrong has a safe type.
macro_rules! library {
    ($(#[$doc:meta])* $name:ident { $($field:ident = $symbol:literal: $function:ty;)+ }) => {
        $(#[$doc])*
        pub struct $name {
            $(pub $field: $function,)+
            /// The functions live as long as it does.
            _library: Library,
        }

        impl $name {
            pub fn open(path: &Path) -> Result<Self> {
                let library = open_library(path)?;
                Ok(Self {
                    $($field: {
                        // SAFETY: the type is the one of this function in SDL's own header.
                        let found = unsafe { library.get::<$function>($symbol) };
                        *found.map_err(Error::other)?
                    },)+
                    _library: library,
                })
            }

            pub fn fault(&self) -> Error {
                Error::other(text((self.error)()))
            }
        }
    };
}

library! {
    /// SDL2, or `sdl2-compat`, which answers the same calls with SDL3.
    Sdl2 {
        set_hint = b"SDL_SetHint\0": unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
        init = b"SDL_Init\0": extern "C" fn(u32) -> c_int;
        quit = b"SDL_Quit\0": unsafe extern "C" fn();
        error = b"SDL_GetError\0": extern "C" fn() -> *const c_char;
        poll_event = b"SDL_PollEvent\0": extern "C" fn(&mut EventBytes) -> c_int;
        rw_from_file = b"SDL_RWFromFile\0": unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void;
        add_mappings = b"SDL_GameControllerAddMappingsFromRW\0": unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

        count = b"SDL_NumJoysticks\0": extern "C" fn() -> c_int;
        is_controller = b"SDL_IsGameController\0": extern "C" fn(c_int) -> c_int;
        id_at = b"SDL_JoystickGetDeviceInstanceID\0": extern "C" fn(c_int) -> i32;
        guid_at = b"SDL_JoystickGetDeviceGUID\0": extern "C" fn(c_int) -> Guid;
        vendor_at = b"SDL_JoystickGetDeviceVendor\0": extern "C" fn(c_int) -> u16;
        product_at = b"SDL_JoystickGetDeviceProduct\0": extern "C" fn(c_int) -> u16;
        mapping_at = b"SDL_GameControllerMappingForDeviceIndex\0": extern "C" fn(c_int) -> *const c_char;

        open_joystick = b"SDL_JoystickOpen\0": extern "C" fn(c_int) -> Option<&'static Joystick>;
        close_joystick = b"SDL_JoystickClose\0": unsafe extern "C" fn(*const Joystick);
        name = b"SDL_JoystickName\0": extern "C" fn(&Joystick) -> *const c_char;
        serial = b"SDL_JoystickGetSerial\0": extern "C" fn(&Joystick) -> *const c_char;
        kind = b"SDL_JoystickGetType\0": extern "C" fn(&Joystick) -> c_int;
        player_index = b"SDL_JoystickGetPlayerIndex\0": extern "C" fn(&Joystick) -> c_int;
        buttons = b"SDL_JoystickNumButtons\0": extern "C" fn(&Joystick) -> c_int;
        axes = b"SDL_JoystickNumAxes\0": extern "C" fn(&Joystick) -> c_int;
        hats = b"SDL_JoystickNumHats\0": extern "C" fn(&Joystick) -> c_int;
        rest = b"SDL_JoystickGetAxisInitialState\0": extern "C" fn(&Joystick, c_int, &mut i16) -> c_int;
        power = b"SDL_JoystickCurrentPowerLevel\0": extern "C" fn(&Joystick) -> c_int;

        open_controller = b"SDL_GameControllerOpen\0": extern "C" fn(c_int) -> Option<&'static Controller>;
        close_controller = b"SDL_GameControllerClose\0": unsafe extern "C" fn(*const Controller);
        has_button = b"SDL_GameControllerHasButton\0": extern "C" fn(&Controller, c_int) -> c_int;
        bind_of = b"SDL_GameControllerGetBindForButton\0": extern "C" fn(&Controller, c_int) -> Bind;
    }
}

library! {
    /// SDL3: only for the names its emulators show.
    Sdl3 {
        init = b"SDL_InitSubSystem\0": extern "C" fn(u32) -> bool;
        quit = b"SDL_Quit\0": unsafe extern "C" fn();
        error = b"SDL_GetError\0": extern "C" fn() -> *const c_char;
        gamepads = b"SDL_GetGamepads\0": extern "C" fn(&mut c_int) -> *mut u32;
        free = b"SDL_free\0": unsafe extern "C" fn(*mut c_void);
        name_of = b"SDL_GetGamepadNameForID\0": extern "C" fn(u32) -> *const c_char;
        vendor_of = b"SDL_GetGamepadVendorForID\0": extern "C" fn(u32) -> u16;
        product_of = b"SDL_GetGamepadProductForID\0": extern "C" fn(u32) -> u16;
        path_of = b"SDL_GetGamepadPathForID\0": extern "C" fn(u32) -> *const c_char;
        number_of = b"SDL_GetGamepadPlayerIndexForID\0": extern "C" fn(u32) -> c_int;
        guid_of = b"SDL_GetGamepadGUIDForID\0": extern "C" fn(u32) -> Guid;
        open_gamepad = b"SDL_OpenGamepad\0": extern "C" fn(u32) -> Option<&'static Controller>;
        serial = b"SDL_GetGamepadSerial\0": extern "C" fn(&Controller) -> *const c_char;
    }
}

impl Sdl2 {
    /// Since SDL 2.24. An emulator may ship an older one: the path is then empty.
    pub fn path(&self, joystick: &Joystick) -> String {
        type PathOf = extern "C" fn(&Joystick) -> *const c_char;
        // SAFETY: the type is the one of SDL_joystick.h.
        let found = unsafe { self._library.get::<PathOf>(b"SDL_JoystickPath\0") };
        found.map_or_else(|_| String::new(), |path_of| text(path_of(joystick)))
    }
}

/// Null is empty. The text belongs to SDL and is copied at once.
pub fn text(words: *const c_char) -> String {
    if words.is_null() {
        return String::new();
    }
    // SAFETY: SDL gives a text that ends with a zero, valid until its next call on this thread.
    unsafe { CStr::from_ptr(words) }.to_string_lossy().into_owned()
}
