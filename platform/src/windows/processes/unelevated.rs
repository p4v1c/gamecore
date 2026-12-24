//! The player's own rights, from a server that has more.
//!
//! The server is an administrator; a program that shows pages of the internet must not be. A process cannot
//! lower itself, but it takes its rights from its parent: so the parent named for it is the player's shell,
//! which Windows started with the player's.

use std::{
    ffi::{OsString, c_void},
    os::windows::{
        ffi::OsStringExt,
        io::{FromRawHandle, OwnedHandle},
    },
};

use windows::Win32::{
    Foundation::HANDLE,
    Security::{
        DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetTokenInformation, LABEL_SECURITY_INFORMATION,
        OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        SetKernelObjectSecurity, TOKEN_ACCESS_MASK, TOKEN_DUPLICATE, TOKEN_ELEVATION_TYPE, TOKEN_QUERY,
        TokenElevationType, TokenElevationTypeFull, TokenElevationTypeLimited,
    },
    Storage::FileSystem::{READ_CONTROL, WRITE_DAC, WRITE_OWNER},
    System::Threading::{
        OpenProcessToken, PROCESS_ACCESS_RIGHTS, PROCESS_CREATE_PROCESS, PROCESS_DUP_HANDLE,
        PROCESS_QUERY_LIMITED_INFORMATION,
    },
};
use windows::core::PCWSTR;

use super::{
    inspect::{every_process, open, own_session, session_of},
    raw,
};

/// Explorer on a desktop; in the console, the program that keeps GameCore on the screen, whose former
/// edition was in Python.
const SHELLS: [&str; 3] = ["explorer.exe", "gamecore-session.exe", "pythonw.exe"];

windows_core::link!("userenv.dll" "system" fn CreateEnvironmentBlock(block: *mut *mut c_void, token: HANDLE, inherits: windows_core::BOOL) -> windows_core::BOOL);
windows_core::link!("userenv.dll" "system" fn DestroyEnvironmentBlock(block: *const c_void) -> windows_core::BOOL);

/// Whether this process has rights the player's own programs lack. Not without UAC, nor from a checkout.
pub fn is_needed() -> bool {
    elevation(std::process::id()) == Some(TokenElevationTypeFull)
}

/// Which half of an administrator's sign-in a process has.
fn elevation(pid: u32) -> Option<TOKEN_ELEVATION_TYPE> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let token = token_of(&process, TOKEN_QUERY).ok()?;
    let (mut kind, mut used) = (TOKEN_ELEVATION_TYPE::default(), 0);
    let size = size_of_val(&kind) as u32;
    // SAFETY: `kind` is what this question fills, and its size is given.
    unsafe {
        GetTokenInformation(
            raw(&token),
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size,
            &raw mut used,
        )
    }
    .ok()?;
    Some(kind)
}

fn token_of(process: &OwnedHandle, rights: TOKEN_ACCESS_MASK) -> windows::core::Result<OwnedHandle> {
    let mut token = HANDLE::default();
    // SAFETY: the handle is open and `token` lives through the call.
    unsafe { OpenProcessToken(raw(process), rights, &raw mut token) }?;
    // SAFETY: the call gave this handle to us alone.
    Ok(unsafe { OwnedHandle::from_raw_handle(token.0) })
}

pub struct Shell {
    pub process: OwnedHandle,
}

impl Shell {
    /// The one of this Windows session that has only the player's rights.
    pub fn find() -> Option<Self> {
        let here = own_session()?;
        let rights = PROCESS_CREATE_PROCESS
            | PROCESS_DUP_HANDLE
            | PROCESS_QUERY_LIMITED_INFORMATION
            | PROCESS_ACCESS_RIGHTS(READ_CONTROL.0);
        every_process()
            .into_iter()
            .filter(|(pid, name)| SHELLS.contains(&name.as_str()) && session_of(*pid) == Some(here))
            .filter(|(pid, _)| elevation(*pid) == Some(TokenElevationTypeLimited))
            .find_map(|(pid, _)| Some(Self { process: open(pid, rights).ok()? }))
    }

    /// The variables Windows gives to what the player starts.
    pub fn variables(&self) -> windows::core::Result<Vec<(OsString, OsString)>> {
        let token = token_of(&self.process, TOKEN_QUERY | TOKEN_DUPLICATE)?;
        let mut block = std::ptr::null_mut();
        // SAFETY: `block` lives through the call and receives a block we give back below.
        unsafe { CreateEnvironmentBlock(&raw mut block, raw(&token), false.into()) }.ok()?;
        // SAFETY: the block was just made by the call above.
        let variables = unsafe { read_block(block.cast()) };
        // SAFETY: the same block, not read any more.
        let _ = unsafe { DestroyEnvironmentBlock(block) };
        Ok(variables)
    }

    /// Makes a new process the player's own. What the server creates belongs to the administrators, and the
    /// program would be refused its own token: Chromium's sandbox started nothing, no page ever loaded.
    pub fn give_ownership(&self, process: &OwnedHandle, thread: &OwnedHandle) -> windows::core::Result<()> {
        belong_like(&self.process, process)?;
        belong_like(&self.process, thread)?;
        let theirs = token_of(&self.process, TOKEN_ACCESS_MASK(READ_CONTROL.0))?;
        let its = token_of(process, TOKEN_ACCESS_MASK(WRITE_DAC.0 | WRITE_OWNER.0))?;
        belong_like(&theirs, &its)
    }
}

/// # Safety
/// `block` is texts that end with a zero each, and an empty one at the end.
unsafe fn read_block(mut block: *const u16) -> Vec<(OsString, OsString)> {
    let mut variables = Vec::new();
    loop {
        let text = PCWSTR(block);
        // SAFETY: `block` is at the start of a text of the block.
        let letters = unsafe { text.as_wide() };
        if letters.is_empty() {
            return variables;
        }
        // `=C:=C:\folder` has its first `=` in its name.
        let equals = letters.iter().skip(1).position(|letter| *letter == u16::from(b'='));
        if let Some((name, value)) = equals.and_then(|at| letters.split_at_checked(at + 1)) {
            variables
                .push((OsString::from_wide(name), OsString::from_wide(value.get(1..).unwrap_or_default())));
        }
        // SAFETY: over the zero that ended this text; the block has at least one more letter.
        block = unsafe { block.add(letters.len() + 1) };
    }
}

/// Gives `target` the owner, the access list and the integrity of `source`. An object of a higher integrity
/// refuses the player's programs even when its list lets them in.
fn belong_like(source: &OwnedHandle, target: &OwnedHandle) -> windows::core::Result<()> {
    let what = OBJECT_SECURITY_INFORMATION(
        OWNER_SECURITY_INFORMATION.0 | DACL_SECURITY_INFORMATION.0 | LABEL_SECURITY_INFORMATION.0,
    );
    let mut size = 0;
    // SAFETY: without a place it only says the size. That is told as an error.
    let _ = unsafe { GetKernelObjectSecurity(raw(source), what.0, None, 0, &raw mut size) };
    let mut room = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
    let descriptor = PSECURITY_DESCRIPTOR(room.as_mut_ptr().cast());
    // SAFETY: the room has the size that was asked for.
    unsafe { GetKernelObjectSecurity(raw(source), what.0, Some(descriptor), size, &raw mut size) }?;
    // SAFETY: the descriptor was just filled and lives through the call.
    unsafe { SetKernelObjectSecurity(raw(target), what, descriptor) }
}
