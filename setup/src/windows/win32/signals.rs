//! Named objects two programs of one sign-in find each other by.

use std::{os::windows::io::OwnedHandle, time::Duration};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HLOCAL, LocalFree, WAIT_OBJECT_0,
        },
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenMutexW,
            SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
        },
    },
    core::HSTRING,
};

use super::{own, raw};

/// SYSTEM and administrators: everything. Who is signed in: wait and set. The last part lets a program
/// without rights write to what one with rights made: without it, the shortcut started a second GameCore.
const OPEN_TO_THE_PLAYER: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x100003;;;IU)S:(ML;;NW;;;ME)";

struct Access(PSECURITY_DESCRIPTOR);

impl Access {
    fn new() -> Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text ends with a zero; what is received is given back below.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(OPEN_TO_THE_PLAYER),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }?;
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: made by the call above, and given back once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// There as long as it is held, and gone with this program.
pub struct Mutex {
    _held: OwnedHandle,
}

impl Mutex {
    /// `None`: another program has it.
    pub fn take(name: &str) -> Result<Option<Self>> {
        if is_held(name) {
            return Ok(None);
        }
        let access = Access::new()?;
        let attributes = access.attributes();
        // SAFETY: the attributes and the name live through the call.
        let made = unsafe { CreateMutexW(Some(&raw const attributes), false, &HSTRING::from(name)) };
        // SAFETY: a plain call, before any other one.
        let is_older = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        // SAFETY: the call gave this handle to us alone.
        let held = unsafe { own(made.with_context(|| name.to_owned())?) };
        Ok((!is_older).then_some(Self { _held: held }))
    }
}

/// Also one we may not open: its owner has more rights than we do.
pub fn is_held(name: &str) -> bool {
    // SAFETY: the name ends with a zero.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name)) } {
        Ok(handle) => {
            // SAFETY: the call gave this handle to us alone.
            drop(unsafe { own(handle) });
            true
        }
        Err(error) => error.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Set by one program, heard once by another.
pub struct Signal(OwnedHandle);

impl Signal {
    pub fn create(name: &str) -> Result<Self> {
        let access = Access::new()?;
        let attributes = access.attributes();
        // SAFETY: the attributes and the name live through the call.
        let made = unsafe { CreateEventW(Some(&raw const attributes), false, false, &HSTRING::from(name)) };
        // SAFETY: the call gave this handle to us alone.
        Ok(Self(unsafe { own(made.with_context(|| name.to_owned())?) }))
    }

    /// Whether it was set, by the end of this time at the latest.
    pub fn heard(&self, limit: Duration) -> bool {
        // SAFETY: the handle is open.
        let answer = unsafe { WaitForSingleObject(raw(&self.0), limit.as_millis() as u32) };
        answer == WAIT_OBJECT_0
    }
}

/// `false`: nobody listens.
pub fn send(name: &str) -> bool {
    // SAFETY: the name ends with a zero.
    let opened = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) };
    let Ok(event) = opened else { return false };
    // SAFETY: the call gave this handle to us alone.
    let event = unsafe { own(event) };
    // SAFETY: the handle is open.
    unsafe { SetEvent(raw(&event)) }.is_ok()
}
