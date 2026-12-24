//! The accounts of the PC, and the automatic sign-in.

use anyhow::{Context, Result, bail};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, STATUS_OBJECT_NAME_NOT_FOUND, WIN32_ERROR},
        Security::{
            Authentication::Identity::{
                LSA_HANDLE, LSA_OBJECT_ATTRIBUTES, LSA_UNICODE_STRING, LsaClose, LsaNtStatusToWinError,
                LsaOpenPolicy, LsaStorePrivateData,
            },
            Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW},
            LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LogonUserW, LookupAccountNameW,
            LookupAccountSidW, PSID, SID_NAME_USE,
        },
        System::RemoteDesktop::{
            WTS_INFO_CLASS, WTSDomainName, WTSFreeMemory, WTSGetActiveConsoleSessionId,
            WTSQuerySessionInformationW, WTSUserName,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

use super::text::{from_wide, wide};
use crate::secret::Secret;

/// `POLICY_CREATE_SECRET`: all that is needed to store one.
const CREATE_SECRET: u32 = 0x20;
/// `UF_DONT_EXPIRE_PASSWD`.
const NEVER_EXPIRES: u32 = 0x1_0000;

windows::core::link!("netapi32.dll" "system" fn NetUserGetInfo(server: PCWSTR, user: PCWSTR, level: u32, answer: *mut *mut core::ffi::c_void) -> u32);
windows::core::link!("netapi32.dll" "system" fn NetUserSetInfo(server: PCWSTR, user: PCWSTR, level: u32, value: *const core::ffi::c_void, wrong: *mut u32) -> u32);
windows::core::link!("netapi32.dll" "system" fn NetApiBufferFree(buffer: *const core::ffi::c_void) -> u32);

/// `USER_INFO_1`.
#[repr(C)]
struct Basics {
    name: PWSTR,
    password: PWSTR,
    password_age: u32,
    kind: u32,
    home: PWSTR,
    comment: PWSTR,
    flags: u32,
    script: PWSTR,
}

/// `USER_INFO_24`.
#[repr(C)]
struct Online {
    is_online: BOOL,
    flags: u32,
    provider: PWSTR,
    principal: PWSTR,
    sid: PSID,
}

/// An answer of the account functions, given back when it is dropped.
struct Answer(*mut core::ffi::c_void);

impl Drop for Answer {
    fn drop(&mut self) {
        // SAFETY: given by `NetUserGetInfo`, and given back once.
        unsafe { NetApiBufferFree(self.0) };
    }
}

fn ask(user: &str, level: u32) -> Option<Answer> {
    let mut answer = std::ptr::null_mut();
    let user = HSTRING::from(user);
    // SAFETY: the name ends with a zero, and `answer` receives what `Answer` gives back.
    let code = unsafe { NetUserGetInfo(PCWSTR::null(), PCWSTR(user.as_ptr()), level, &raw mut answer) };
    (code == 0 && !answer.is_null()).then_some(Answer(answer))
}

/// The address of the Microsoft account this account of the PC is linked to. `None`: it is a local one.
/// Empty: linked, and Windows does not say to which.
pub fn microsoft_address(user: &str) -> Option<String> {
    let answer = ask(user, 24)?;
    // SAFETY: this level gives this structure.
    let online = unsafe { answer.0.cast::<Online>().read() };
    if !online.is_online.as_bool() {
        return None;
    }
    if online.principal.is_null() {
        return Some(String::new());
    }
    // SAFETY: the text is in the answer, which is still held, and ends with a zero.
    Some(unsafe { online.principal.to_string() }.unwrap_or_default())
}

fn flags(user: &str) -> Option<u32> {
    let answer = ask(user, 1)?;
    // SAFETY: this level gives this structure.
    Some(unsafe { answer.0.cast::<Basics>().read() }.flags)
}

/// `None`: no such account on this PC.
pub fn password_expires(user: &str) -> Option<bool> {
    Some(flags(user)? & NEVER_EXPIRES == 0)
}

pub fn set_password_expires(user: &str, expires: bool) -> Result<()> {
    let flags = flags(user).with_context(|| format!("there is no account {user}"))?;
    let wanted = if expires { flags & !NEVER_EXPIRES } else { flags | NEVER_EXPIRES };
    let wide = HSTRING::from(user);
    // SAFETY: level 1008 takes one number.
    let code = unsafe {
        NetUserSetInfo(
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            1008,
            (&raw const wanted).cast(),
            std::ptr::null_mut(),
        )
    };
    WIN32_ERROR(code).ok().with_context(|| format!("the account {user} cannot be changed"))
}

/// `S-1-5-21-...` of an account, by `name` or `DOMAIN\name`.
pub fn sid_of(name: &str) -> Result<String> {
    // At home a PC may have the name of its only account, and the bare name is then the PC.
    let wide = HSTRING::from(name);
    let (mut size, mut domain_size) = (0, 0);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: without a place it only says the sizes. That is told as an error.
    let _ = unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            &wide,
            None,
            &raw mut size,
            None,
            &raw mut domain_size,
            &raw mut kind,
        )
    };
    let mut room = vec![0_u32; (size as usize).div_ceil(size_of::<u32>())];
    let mut domain = vec![0_u16; domain_size as usize];
    let sid = PSID(room.as_mut_ptr().cast());
    // SAFETY: both places have the sizes that were asked for.
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            &wide,
            Some(sid),
            &raw mut size,
            Some(PWSTR(domain.as_mut_ptr())),
            &raw mut domain_size,
            &raw mut kind,
        )
    }
    .with_context(|| format!("there is no account {name}"))?;
    sid_text(sid)
}

/// `sid` is a live one: every caller has just been given it by Windows.
pub(super) fn sid_text(sid: PSID) -> Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is live, and `text` receives what is given back below.
    unsafe { ConvertSidToStringSidW(sid, &raw mut text) }?;
    // SAFETY: just made, with a zero at its end.
    let name = unsafe { text.to_string() };
    // SAFETY: made by the call above, read already, and given back once.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    Ok(name?)
}

/// `DOMAIN\name` of an account: the names of groups are translated on each PC.
pub fn name_of(sid: &str) -> Result<String> {
    let mut place = PSID::default();
    // SAFETY: the text ends with a zero, and `place` receives what is given back below.
    unsafe { ConvertStringSidToSidW(&HSTRING::from(sid), &raw mut place) }?;
    let (mut name, mut domain) = ([0_u16; 256], [0_u16; 256]);
    let (mut size, mut domain_size) = (name.len() as u32, domain.len() as u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the sid is live and both places have the sizes that are given.
    let answer = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            place,
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut size,
            Some(PWSTR(domain.as_mut_ptr())),
            &raw mut domain_size,
            &raw mut kind,
        )
    };
    // SAFETY: made by the call above, and given back once.
    unsafe { LocalFree(Some(HLOCAL(place.0))) };
    answer.with_context(|| format!("there is no account {sid}"))?;
    Ok(format!(r"{}\{}", from_wide(&domain), from_wide(&name)))
}

/// `(DOMAIN, name)` of who is signed in on the screen of the PC.
pub fn at_the_screen() -> Option<(String, String)> {
    // SAFETY: a plain call.
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    let name = session_text(session, WTSUserName).filter(|name| !name.is_empty())?;
    Some((session_text(session, WTSDomainName).unwrap_or_default(), name))
}

fn session_text(session: u32, what: WTS_INFO_CLASS) -> Option<String> {
    let (mut text, mut size) = (PWSTR::null(), 0);
    // SAFETY: both places live through the call; `text` receives what is given back below.
    unsafe { WTSQuerySessionInformationW(None, session, what, &raw mut text, &raw mut size) }.ok()?;
    // SAFETY: just given, with a zero at its end.
    let found = unsafe { text.to_string() };
    // SAFETY: given by the call above, read already, and given back once.
    unsafe { WTSFreeMemory(text.0.cast()) };
    found.ok()
}

/// Whether this password signs the account in at the PC. The error of Windows when it does not.
pub fn try_sign_in(domain: &str, name: &str, password: &Secret) -> std::result::Result<(), WIN32_ERROR> {
    let mut token = HANDLE::default();
    // SAFETY: the texts end with a zero, and `token` receives what is closed below.
    let answer = unsafe {
        LogonUserW(
            &HSTRING::from(name),
            &HSTRING::from(domain),
            &HSTRING::from(password.reveal()),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &raw mut token,
        )
    };
    match answer {
        Ok(()) => {
            // SAFETY: the call gave this handle to us alone.
            let _ = unsafe { CloseHandle(token) };
            Ok(())
        }
        Err(error) => Err(WIN32_ERROR::from_error(&error).unwrap_or(WIN32_ERROR(u32::MAX))),
    }
}

/// Keeps a secret where Winlogon reads it, which is not the registry. `None` takes it away.
pub fn store_secret(name: &str, value: Option<&Secret>) -> Result<()> {
    let attributes = LSA_OBJECT_ATTRIBUTES::default();
    let mut policy = LSA_HANDLE::default();
    // SAFETY: empty attributes are what the call asks for; `policy` receives what is closed below.
    let opened = unsafe { LsaOpenPolicy(None, &raw const attributes, CREATE_SECRET, &raw mut policy) };
    said(opened)?;
    let mut name = wide(name);
    let mut secret = value.map(|value| wide(value.reveal()));
    let name = counted(&mut name);
    let data = secret.as_mut().map(counted);
    let stored = match (name, data.transpose()) {
        (Ok(name), Ok(data)) => {
            let data = data.as_ref().map(std::ptr::from_ref);
            // SAFETY: the policy is open; both texts live through the call.
            match unsafe { LsaStorePrivateData(policy, &raw const name, data) } {
                // Nothing to take away: an uninstall that is tried again has done it already.
                STATUS_OBJECT_NAME_NOT_FOUND if data.is_none() => Ok(()),
                status => said(status),
            }
        }
        (Err(error), _) | (_, Err(error)) => Err(error),
    };
    if let Some(secret) = &mut secret {
        secret.fill(0);
        std::hint::black_box(secret);
    }
    // SAFETY: opened above, and closed once.
    let _ = unsafe { LsaClose(policy) };
    stored
}

/// `text` ends with a zero, which is not counted.
fn counted(text: &mut Vec<u16>) -> Result<LSA_UNICODE_STRING> {
    let size = text.len() * size_of::<u16>();
    let Ok(room) = u16::try_from(size) else { bail!("a text of {size} bytes is no secret of an account") };
    Ok(LSA_UNICODE_STRING { Length: room - 2, MaximumLength: room, Buffer: PWSTR(text.as_mut_ptr()) })
}

fn said(status: windows::Win32::Foundation::NTSTATUS) -> Result<()> {
    if status.is_ok() {
        return Ok(());
    }
    // SAFETY: a plain call.
    let code = unsafe { LsaNtStatusToWinError(status) };
    WIN32_ERROR(code).ok().context("the password of the automatic sign-in cannot be kept")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs an administrator"]
    fn a_secret_that_is_gone_can_be_taken_away_again() {
        store_secret("GameCoreTest-none", None).unwrap();
    }
}
