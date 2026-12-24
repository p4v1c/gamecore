//! Who may read and write a file or a folder, in the language of security descriptors.

use std::path::Path;

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{
            ACL,
            Authorization::{
                ConvertSecurityDescriptorToStringSecurityDescriptorW,
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
                SE_FILE_OBJECT, SetNamedSecurityInfoW,
            },
            DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
            OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
            UNPROTECTED_DACL_SECURITY_INFORMATION,
        },
        Storage::FileSystem::GetVolumeInformationW,
    },
    core::{BOOL, HSTRING, PWSTR},
};

use super::{accounts::sid_text, text::from_wide};

/// Given back when it is dropped.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows made it for us, and it is given back once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

fn of(path: &Path) -> Result<Descriptor> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the path ends with a zero, and `descriptor` receives what `Descriptor` gives back.
    unsafe {
        GetNamedSecurityInfoW(
            &HSTRING::from(path),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &raw mut descriptor,
        )
    }
    .ok()
    .with_context(|| format!("the rights on {}", path.display()))?;
    Ok(Descriptor(descriptor))
}

/// `D:PAI(A;OICI;FA;;;SY)...`
pub fn access(path: &Path) -> Result<String> {
    let descriptor = of(path)?;
    let mut text = PWSTR::null();
    // SAFETY: the descriptor is live, and `text` receives what is given back below.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor.0,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            None,
        )
    }?;
    // SAFETY: just made, with a zero at its end.
    let access = unsafe { text.to_string() };
    // SAFETY: made by the call above, read already, and given back once.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    Ok(access?)
}

/// The sid of who owns it: an owner gives itself every right.
pub fn owner(path: &Path) -> Result<String> {
    let descriptor = of(path)?;
    let (mut sid, mut is_default) = (PSID::default(), BOOL::default());
    // SAFETY: the descriptor is live, and `sid` points into it.
    unsafe { GetSecurityDescriptorOwner(descriptor.0, &raw mut sid, &raw mut is_default) }?;
    sid_text(sid)
}

/// Replaces the list. What is in the folder inherits it. `P` in the list: nothing comes from the folder above.
/// With `O:BA` before the list, the administrators own it too.
pub fn set(path: &Path, list: &str) -> Result<()> {
    let failed = || format!("the rights on {} cannot be changed", path.display());
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the text ends with a zero, and `descriptor` receives what `Descriptor` gives back.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(list),
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
    }
    .with_context(failed)?;
    let descriptor = Descriptor(descriptor);
    let (mut dacl, mut is_there, mut is_default) =
        (std::ptr::null_mut::<ACL>(), BOOL::default(), BOOL::default());
    // SAFETY: the descriptor is live, and `dacl` points into it.
    unsafe {
        GetSecurityDescriptorDacl(descriptor.0, &raw mut is_there, &raw mut dacl, &raw mut is_default)
    }?;
    let mut owner = PSID::default();
    // SAFETY: the descriptor is live, and `owner` points into it; null when the text names none.
    unsafe { GetSecurityDescriptorOwner(descriptor.0, &raw mut owner, &raw mut is_default) }?;
    let owner = (!owner.0.is_null()).then_some(owner);
    let mut what = DACL_SECURITY_INFORMATION
        | if is_protected(list) {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            UNPROTECTED_DACL_SECURITY_INFORMATION
        };
    if owner.is_some() {
        what |= OWNER_SECURITY_INFORMATION;
        // Only this right gives a thing to somebody else than oneself.
        super::token::enable_privilege("SeRestorePrivilege")?;
    }
    // SAFETY: the path ends with a zero; the list and the owner live in the descriptor.
    unsafe {
        SetNamedSecurityInfoW(
            &HSTRING::from(path),
            SE_FILE_OBJECT,
            what,
            owner,
            None,
            Some(dacl.cast_const()),
            None,
        )
    }
    .ok()
    .with_context(failed)
}

/// Whether a list takes nothing from the folder above.
pub fn is_protected(list: &str) -> bool {
    let flags = list.split_once("D:").map_or("", |(_, rest)| rest).split('(').next().unwrap_or_default();
    flags.contains('P')
}

/// Whether the disk of this folder keeps rights at all: exFAT and FAT32 do not.
pub fn are_kept_on(root: &str) -> bool {
    let mut name = [0_u16; 64];
    // SAFETY: the path ends with a zero; the place carries its size.
    let asked =
        unsafe { GetVolumeInformationW(&HSTRING::from(root), None, None, None, None, Some(&mut name)) };
    asked.is_ok() && ["NTFS", "ReFS"].contains(&from_wide(&name).as_str())
}
