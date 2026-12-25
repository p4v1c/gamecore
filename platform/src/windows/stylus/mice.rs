//! Every mouse of the PC, told apart, whichever program is in front.

use std::{collections::BTreeMap, time::Duration};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{
                GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
                RAWMOUSE, RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIM_TYPEMOUSE,
                RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CallNextHookEx, CreateWindowExW, DestroyWindow, DispatchMessageW, GIDC_REMOVAL, HHOOK,
                HWND_MESSAGE, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, MWMO_INPUTAVAILABLE,
                MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RI_MOUSE_LEFT_BUTTON_DOWN,
                RI_MOUSE_LEFT_BUTTON_UP, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
                WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WM_INPUT_DEVICE_CHANGE,
            },
        },
    },
    core::w,
};

use crate::{Error, MouseEvent, Place, Result};

/// Of the page "generic desktop", the usage "mouse".
const DESKTOP_PAGE: u16 = 1;
const MOUSE: u16 = 2;
/// Of a mouse that says where it is.
const WHOLE_SCREEN: i32 = 65_535;

pub struct Mice {
    window: HWND,
    hook: Option<HHOOK>,
    decoder: Decoder,
}

impl Mice {
    pub fn open(screen: Place) -> Result<Self> {
        // SAFETY: a class Windows has, and constant texts.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(Error::other)?;
        let mice = Self { window, hook: None, decoder: Decoder::of(screen) };
        let asked = RAWINPUTDEVICE {
            usUsagePage: DESKTOP_PAGE,
            usUsage: MOUSE,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: window,
        };
        // SAFETY: one structure with its size. It ends with the window.
        unsafe { RegisterRawInputDevices(&[asked], size_of::<RAWINPUTDEVICE>() as u32) }
            .map_err(Error::other)?;
        Ok(mice)
    }

    pub fn read(&mut self, limit: Duration) -> Vec<MouseEvent> {
        let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: a plain call. The hook runs in here.
        unsafe { MsgWaitForMultipleObjectsEx(None, limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        let mut events = Vec::new();
        let mut message = MSG::default();
        // SAFETY: `message` lives through the call.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_INPUT {
                events.extend(self.packet(HRAWINPUT(message.lParam.0 as *mut _)));
            } else if message.message == WM_INPUT_DEVICE_CHANGE && message.wParam.0 == GIDC_REMOVAL as usize {
                events.push(self.decoder.forget(message.lParam.0 as usize as u64));
            }
            // SAFETY: the message that was just read.
            unsafe { DispatchMessageW(&raw const message) };
        }
        events
    }

    fn packet(&mut self, handle: HRAWINPUT) -> Option<MouseEvent> {
        let mut packet = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let header = size_of::<RAWINPUTHEADER>() as u32;
        // SAFETY: `packet` is as large as `size` says.
        let read = unsafe {
            GetRawInputData(handle, RID_INPUT, Some((&raw mut packet).cast()), &raw mut size, header)
        };
        if read == u32::MAX || packet.header.dwType != RIM_TYPEMOUSE.0 {
            return None;
        }
        // SAFETY: the header says it is a mouse.
        let mouse = unsafe { packet.data.mouse };
        self.decoder.event(packet.header.hDevice.0 as usize as u64, &mouse)
    }

    /// Off the pointer and off every program. `read` sees them all the same.
    pub fn hold(&mut self, is_held: bool) -> Result<()> {
        if is_held == self.hook.is_some() {
            return Ok(());
        }
        if let Some(hook) = self.hook.take() {
            // SAFETY: made below, and undone once.
            return unsafe { UnhookWindowsHookEx(hook) }.map_err(Error::other);
        }
        // SAFETY: a plain call.
        let ours = unsafe { GetModuleHandleW(None) }.map_err(Error::other)?;
        // SAFETY: `swallow` is a function of this program.
        let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(swallow), Some(ours.into()), 0) };
        self.hook = Some(hook.map_err(Error::other)?);
        Ok(())
    }
}

impl Drop for Mice {
    fn drop(&mut self) {
        let _ = self.hold(false);
        // SAFETY: made by `open`, on this thread.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

unsafe extern "system" fn swallow(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
    // SAFETY: Windows gives this structure to a hook of this kind when the code is not negative.
    let is_sent = code >= 0 && unsafe { (*(about.0 as *const MSLLHOOKSTRUCT)).flags } & LLMHF_INJECTED != 0;
    // What a program sends passes: GameCore takes the front with an empty event.
    if code < 0 || is_sent {
        // SAFETY: what was given, as it was given.
        return unsafe { CallNextHookEx(None, code, what, about) };
    }
    LRESULT(1)
}

/// A mouse that says where it is, as that of a virtual machine, is read as one that moves.
struct Decoder {
    screen: Place,
    /// Where each was.
    known: BTreeMap<u64, (i32, i32)>,
    /// Its first packet decides: with two mice at once one packet in a hundred had the wrong flag, and the
    /// arrow flew into a corner.
    is_absolute: BTreeMap<u64, bool>,
}

impl Decoder {
    fn of(screen: Place) -> Self {
        Self { screen, known: BTreeMap::new(), is_absolute: BTreeMap::new() }
    }

    /// `None`: from no mouse, but from a program or a touchpad.
    fn event(&mut self, mouse: u64, packet: &RAWMOUSE) -> Option<MouseEvent> {
        if mouse == 0 {
            return None;
        }
        // SAFETY: both sides of this union are numbers over the same bytes.
        let buttons = u32::from(unsafe { packet.Anonymous.Anonymous.usButtonFlags });
        let left = match buttons {
            down if down & RI_MOUSE_LEFT_BUTTON_DOWN != 0 => Some(true),
            up if up & RI_MOUSE_LEFT_BUTTON_UP != 0 => Some(false),
            _ => None,
        };
        let is_absolute =
            *self.is_absolute.entry(mouse).or_insert(packet.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0);
        let (mut dx, mut dy) = (packet.lLastX, packet.lLastY);
        if is_absolute {
            let on = |at: i32, size: i32| (i64::from(at) * i64::from(size) / i64::from(WHOLE_SCREEN)) as i32;
            let at =
                (on(dx, self.screen.right - self.screen.left), on(dy, self.screen.bottom - self.screen.top));
            let before = self.known.insert(mouse, at).unwrap_or(at);
            (dx, dy) = (at.0 - before.0, at.1 - before.1);
        }
        Some(MouseEvent { mouse, dx, dy, left, is_unplugged: false })
    }

    /// Windows may give its number to another one.
    fn forget(&mut self, mouse: u64) -> MouseEvent {
        self.known.remove(&mouse);
        self.is_absolute.remove(&mouse);
        MouseEvent { mouse, is_unplugged: true, ..MouseEvent::default() }
    }
}
