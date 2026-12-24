//! With whose rights this program runs.

use std::os::windows::io::OwnedHandle;

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{HANDLE, LUID},
        Security::{
            AdjustTokenPrivileges, DuplicateTokenEx, GetTokenInformation, LUID_AND_ATTRIBUTES,
            LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SecurityImpersonation, SetTokenInformation,
            TOKEN_ACCESS_MASK, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER,
            TokenPrimary, TokenSessionId, TokenUser,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
        UI::Shell::IsUserAnAdmin,
    },
    core::{HSTRING, PCWSTR},
};

use super::{accounts, own, raw};

const MAXIMUM_ALLOWED: TOKEN_ACCESS_MASK = TOKEN_ACCESS_MASK(0x0200_0000);

pub fn is_administrator() -> bool {
    // SAFETY: a plain call.
    unsafe { IsUserAnAdmin() }.as_bool()
}

fn own_token(rights: TOKEN_ACCESS_MASK) -> Result<OwnedHandle> {
    // SAFETY: a plain call; what it gives is never closed.
    let this = unsafe { GetCurrentProcess() };
    let mut token = HANDLE::default();
    // SAFETY: `token` lives through the call.
    unsafe { OpenProcessToken(this, rights, &raw mut token) }?;
    // SAFETY: the call gave this handle to us alone.
    Ok(unsafe { own(token) })
}

/// `S-1-5-21-...` of the account this program runs as. The variables of the environment do not say it: over SSH
/// they name the workgroup.
pub fn own_sid() -> Result<String> {
    let token = own_token(TOKEN_QUERY)?;
    // In whole pointers: the answer begins with one.
    let mut answer = [0_usize; 32];
    let (size, mut needed) = (size_of_val(&answer) as u32, 0);
    let place = answer.as_mut_ptr().cast();
    // SAFETY: the place has the size that is given.
    unsafe { GetTokenInformation(raw(&token), TokenUser, Some(place), size, &raw mut needed) }?;
    // SAFETY: this question is answered with this structure, whose pointer is into `answer`.
    let user = unsafe { answer.as_ptr().cast::<TOKEN_USER>().read() };
    accounts::sid_text(user.User.Sid)
}

/// An administrator has it, switched off.
pub fn enable_privilege(name: &str) -> Result<()> {
    let token = own_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY)?;
    let mut luid = LUID::default();
    // SAFETY: the name ends with a zero, and `luid` lives through the call.
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), &HSTRING::from(name), &raw mut luid) }?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
    };
    // SAFETY: `wanted` holds the one privilege it announces.
    unsafe { AdjustTokenPrivileges(raw(&token), false, Some(&raw const wanted), 0, None, None) }
        .with_context(|| format!("{name} cannot be used"))
}

/// Our own rights, in another session: only a service of the system may.
pub fn own_rights_in(session: u32) -> Result<OwnedHandle> {
    let token = own_token(MAXIMUM_ALLOWED)?;
    let mut copy = HANDLE::default();
    // SAFETY: the token is open and `copy` lives through the call.
    unsafe {
        DuplicateTokenEx(
            raw(&token),
            MAXIMUM_ALLOWED,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &raw mut copy,
        )
    }?;
    // SAFETY: the call gave this handle to us alone.
    let copy = unsafe { own(copy) };
    let size = size_of_val(&session) as u32;
    // SAFETY: this question takes one number, whose size is given.
    unsafe { SetTokenInformation(raw(&copy), TokenSessionId, (&raw const session).cast(), size) }?;
    Ok(copy)
}
