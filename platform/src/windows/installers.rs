//! The registry, and the installers of other makers.

use std::{
    env,
    ffi::OsString,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, GENERIC_ALL, WIN32_ERROR,
        },
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WOW64_32KEY,
                KEY_WOW64_64KEY, REG_ROUTINE_FLAGS, REG_SAM_FLAGS, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
                RRF_SUBKEY_WOW6464KEY, RegCloseKey, RegDeleteKeyValueW, RegDeleteTreeW, RegEnumKeyExW,
                RegGetValueW, RegOpenKeyExW,
            },
            StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK},
            Threading::{CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW},
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use crate::{Error, Hive, Installers, Result, ask};

/// A name of a key has 255 letters at most.
const LONGEST_NAME: usize = 256;
const LONGEST_VALUE: usize = 4096;
const SIGNATURE_LIMIT: Duration = Duration::from_secs(120);
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// The path of the file goes by the environment: written in the command, a quote in it would be code.
const SIGNATURE: &str = "$s = Get-AuthenticodeSignature -LiteralPath $env:GAMECORE_CHECKED_FILE; if \
    ($s.Status -eq 'Valid') { $s.SignerCertificate.GetNameInfo('SimpleName', $false) }";

#[derive(Default)]
pub struct WindowsInstallers;

impl Installers for WindowsInstallers {
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>> {
        let Some(key) = Key::open(hive, key)? else { return Ok(Vec::new()) };
        let mut names = Vec::new();
        loop {
            let mut name = [0_u16; LONGEST_NAME];
            let mut length = name.len() as u32;
            let index = names.len() as u32;
            // SAFETY: the key is open, and the buffer and its length go together.
            let answer = unsafe {
                RegEnumKeyExW(
                    key.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &raw mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if answer == ERROR_NO_MORE_ITEMS {
                return Ok(names);
            }
            answer.ok().map_err(Error::other)?;
            names.push(String::from_utf16_lossy(name.get(..length as usize).unwrap_or_default()));
        }
    }

    fn value(&self, hive: Hive, key: &str, name: &str) -> Option<String> {
        let mut text = vec![0_u16; LONGEST_VALUE];
        let mut size = size_of_val(text.as_slice()) as u32;
        // SAFETY: the names live through the call; the flags let only a text be written, which is ended with a
        // zero, and the buffer and its size go together.
        let answer = unsafe {
            RegGetValueW(
                root(hive),
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ | view(hive),
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        let length = text.iter().position(|unit| *unit == 0)?;
        (answer.is_ok()).then(|| String::from_utf16_lossy(text.get(..length).unwrap_or_default()))
    }

    fn forget_value(&self, hive: Hive, key: &str, name: &str) -> Result<()> {
        // SAFETY: the names live through the call.
        gone(unsafe { RegDeleteKeyValueW(root(hive), &HSTRING::from(key), &HSTRING::from(name)) })
    }

    fn forget_key(&self, hive: Hive, key: &str) -> Result<()> {
        // An empty name would be the whole hive.
        if key.is_empty() {
            return Err(Error::other("no key was named"));
        }
        // SAFETY: the name lives through the call.
        gone(unsafe { RegDeleteTreeW(root(hive), &HSTRING::from(key)) })
    }

    fn signer(&self, program: &Path) -> Result<Option<String>> {
        let windows = env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let shell = windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = Command::new(shell);
        command.args(["-NoProfile", "-NonInteractive", "-Command", SIGNATURE]);
        let answer = ask(command.env("GAMECORE_CHECKED_FILE", program), SIGNATURE_LIMIT)?;
        Ok(Some(answer.stdout.trim().to_owned()).filter(|name| !name.is_empty()))
    }

    fn run(&self, installer: &Path, args: &[OsString], limit: Duration) -> Result<i32> {
        Ok(ask(Command::new(installer).args(args), limit)?.code.unwrap_or(-1))
    }

    fn run_unseen(
        &self,
        program: &Path,
        args: &str,
        is_done: &mut dyn FnMut() -> bool,
        limit: Duration,
    ) -> Result<bool> {
        let name = HSTRING::from("GameCore installs");
        // SAFETY: the name lives through the call, and the rest is not given.
        let desktop = unsafe {
            CreateDesktopW(&name, PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)
        };
        let _desktop = Desktop(desktop.map_err(Error::other)?);
        start_on(&name, program, args).map_err(Error::other)?;
        let start = Instant::now();
        while start.elapsed() < limit {
            if is_done() {
                return Ok(true);
            }
            thread::sleep(LOOK_EVERY);
        }
        Ok(false)
    }
}

fn start_on(desktop: &HSTRING, program: &Path, args: &str) -> windows::core::Result<()> {
    let mut line: Vec<u16> =
        format!("\"{}\" {args}", program.display()).encode_utf16().chain(Some(0)).collect();
    let folder = HSTRING::from(program.parent().unwrap_or(program).as_os_str());
    let info = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_ptr().cast_mut()),
        ..STARTUPINFOW::default()
    };
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: the line ends with a zero and may be written to; the names, which the call only reads, and the
    // rest live through it.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            &folder,
            &raw const info,
            &raw mut made,
        )
    }?;
    for handle in [made.hProcess, made.hThread] {
        // SAFETY: the call gave both handles to us alone.
        drop(unsafe { OwnedHandle::from_raw_handle(handle.0) });
    }
    Ok(())
}

struct Desktop(HDESK);

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: it was made by us. Windows keeps it for the programs still on it.
        let _ = unsafe { CloseDesktop(self.0) };
    }
}

struct Key(HKEY);

impl Key {
    /// `None`: there is no such key.
    fn open(hive: Hive, name: &str) -> Result<Option<Self>> {
        let view = if hive == Hive::Machine32 { KEY_WOW64_32KEY } else { KEY_WOW64_64KEY };
        let rights = REG_SAM_FLAGS(KEY_READ.0 | view.0);
        let mut key = HKEY::default();
        // SAFETY: the name and `key` live through the call.
        let answer = unsafe { RegOpenKeyExW(root(hive), &HSTRING::from(name), None, rights, &raw mut key) };
        if is_absent(answer) {
            return Ok(None);
        }
        answer.ok().map_err(Error::other)?;
        Ok(Some(Self(key)))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it was opened by us, and nobody else closes it.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn root(hive: Hive) -> HKEY {
    match hive {
        Hive::User => HKEY_CURRENT_USER,
        Hive::Users => HKEY_USERS,
        Hive::Machine | Hive::Machine32 => HKEY_LOCAL_MACHINE,
    }
}

fn view(hive: Hive) -> REG_ROUTINE_FLAGS {
    if hive == Hive::Machine32 { RRF_SUBKEY_WOW6432KEY } else { RRF_SUBKEY_WOW6464KEY }
}

fn is_absent(answer: WIN32_ERROR) -> bool {
    answer == ERROR_FILE_NOT_FOUND || answer == ERROR_PATH_NOT_FOUND
}

fn gone(answer: WIN32_ERROR) -> Result<()> {
    if is_absent(answer) { Ok(()) } else { answer.ok().map_err(Error::other) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_is_read_and_what_is_absent_is_no_error() {
        let windows = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(WindowsInstallers.value(Hive::Machine, windows, "SystemRoot").is_some());
        assert_eq!(WindowsInstallers.value(Hive::Machine, windows, "No such value"), None);
        assert!(WindowsInstallers.keys(Hive::Machine, windows).unwrap().len() > 5);
        assert!(WindowsInstallers.keys(Hive::User, r"Software\No such key of GameCore").unwrap().is_empty());
        WindowsInstallers.forget_value(Hive::User, r"Software\No such key of GameCore", "x").unwrap();
        assert!(WindowsInstallers.forget_key(Hive::User, "").is_err());
    }

    #[test]
    fn a_program_nobody_signed_has_no_signer() {
        let own = env::current_exe().unwrap();
        assert_eq!(WindowsInstallers.signer(&own).unwrap(), None);
    }
}
