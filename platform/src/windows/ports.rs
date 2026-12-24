//! Windows: ports. It has no executable bit, so the owner's list says which files may run; the backend reads
//! that list, and `gamecore port` alone writes it.

use std::{
    env,
    fs::{self, File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
};

use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HANDLE, HWND, WAIT_FAILED, WAIT_TIMEOUT},
        Storage::FileSystem::FILE_SHARE_READ,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::{
                IShellLinkW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SLGP_RAWPATH, ShellExecuteExW,
                ShellLink,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, Interface, PCWSTR, w},
};

use super::com;
use crate::{
    Error, PortCommand, PortDesk, PortPermission, PortProgram, Ports, Result, roots::Roots, windows_script,
};

/// The longest text a `.lnk` can hold. Windows cuts at the size of the buffer and says nothing.
const LONGEST: usize = 1 << 16;
/// Our own mark on the second start, the one Windows gave the rights to.
const ELEVATED: &str = "--elevated";
/// Short, or Ctrl+C has no effect.
const WAIT_MS: u32 = 500;
/// Written by the installer, readable by administrators only.
const SESSION: &str = "session.env";

#[derive(Default)]
pub struct WindowsPorts;

impl Ports for WindowsPorts {
    fn suffix(&self) -> &'static str {
        ".cmd"
    }

    fn needs_permission(&self, file: &Path) -> bool {
        file.extension()
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("cmd") || suffix.eq_ignore_ascii_case("lnk"))
    }

    fn permission(&self, _script: &Path) -> Result<PortPermission> {
        Ok(PortPermission::IfListed)
    }

    fn give_permission(&self, _script: &Path, _held: &File, _is_given: bool) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn hold(&self, script: &Path) -> Result<File> {
        Ok(OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(script)?)
    }

    fn shortcut(&self, file: &Path) -> Result<Vec<String>> {
        read_shortcut(file).map_err(Error::other)
    }

    fn comment<'a>(&self, line: &'a str) -> Option<&'a str> {
        windows_script::comment(line)
    }

    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf {
        windows_script::expand(written, script, home)
    }

    fn command(&self, script: &Path) -> PortCommand {
        PortCommand { program: script.to_owned(), args: Vec::new() }
    }

    fn script(&self, program: &PortProgram<'_>) -> String {
        windows_script::text(program)
    }

    fn is_program(&self, file: &Path) -> bool {
        file.is_file() && file.extension().is_some_and(|suffix| suffix.eq_ignore_ascii_case("exe"))
    }

    fn name_fault(&self, name: &str) -> Option<&'static str> {
        windows_script::name_fault(name)
    }

    fn command_desk(&self, found: Roots, args: &[String]) -> Result<PortDesk> {
        let is_elevated = args.first().is_some_and(|arg| arg == ELEVATED);
        // A window that a double-click opened closes with the command, like the one Windows opens for us.
        let here = |roots| Ok(PortDesk::Here { roots, is_own_window: is_elevated || args.is_empty() });
        // Whoever named the folders is obeyed, also when both are one.
        if env::var_os("GAMECORE_DATA").is_some_and(|folder| !folder.is_empty()) {
            return here(found);
        }
        let session = found.state.join(SESSION);
        match fs::read_to_string(&session) {
            Ok(text) => here(windows_script::installed_folders(&text, found)),
            // A checkout: nothing is installed.
            Err(error) if error.kind() == io::ErrorKind::NotFound => here(found),
            // Never twice: a loop of questions.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && !is_elevated => {
                run_elevated(args).map(PortDesk::Elsewhere)
            }
            Err(error) => Err(Error::other(format!("cannot read {}: {error}", session.display()))),
        }
    }
}

/// What a `.lnk` opens, each text in full.
fn read_shortcut(file: &Path) -> windows::core::Result<Vec<String>> {
    com::ensure();
    // SAFETY: COM is set up on this thread; the class and the interface belong together.
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let from: IPersistFile = link.cast()?;
    // SAFETY: the path ends with a zero and lives through the call.
    unsafe { from.Load(&HSTRING::from(file.as_os_str()), STGM_READ) }?;

    let mut buffer = vec![0_u16; LONGEST];
    // SAFETY: the call is told the size of the buffer by its slice; no find data is asked for.
    unsafe { link.GetPath(&mut buffer, ptr::null_mut(), SLGP_RAWPATH.0 as u32) }?;
    let program = text_in(&mut buffer);
    // SAFETY: as above.
    unsafe { link.GetArguments(&mut buffer) }?;
    let args = text_in(&mut buffer);
    // SAFETY: as above.
    unsafe { link.GetWorkingDirectory(&mut buffer) }?;
    let folder = text_in(&mut buffer);
    let or = |text: String, none: &str| if text.is_empty() { none.to_owned() } else { text };
    Ok(vec![
        format!("program:   {}", or(program, "none, it opens something of Windows")),
        format!("arguments: {}", or(args, "none")),
        format!("folder:    {}", or(folder, "none")),
    ])
}

/// Up to the first zero. The buffer is empty again after it.
fn text_in(buffer: &mut [u16]) -> String {
    let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
    let text = String::from_utf16_lossy(buffer.get(..length).unwrap_or_default());
    buffer.fill(0);
    text
}

/// The same command as administrator, in its own window, from the same folder. Gives its exit code.
///
/// It is waited for: a window that closed before the new one is up would hand the keyboard to the desktop, and
/// the answers with it.
fn run_elevated(args: &[String]) -> Result<u32> {
    println!("Windows asks first. Answer Yes.\nThe rest is in a new window.");
    let words: Vec<String> =
        ["port", ELEVATED].into_iter().map(str::to_owned).chain(args.iter().cloned()).collect();
    let program = HSTRING::from(env::current_exe()?.as_os_str());
    let line = HSTRING::from(windows_script::command_line(&words));
    let folder: Vec<u16> = env::current_dir()?.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut asked = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND::default(),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    com::ensure();
    // SAFETY: the size is its own, and every text ends with a zero and outlives the call.
    unsafe { ShellExecuteExW(&mut asked) }.map_err(|error| {
        if error.code() == ERROR_CANCELLED.to_hresult() { Error::Denied } else { Error::other(error) }
    })?;
    if asked.hProcess.is_invalid() {
        return Err(Error::other("Windows gave no process to wait for"));
    }
    let process: HANDLE = asked.hProcess;
    // SAFETY: the flag above makes the handle ours, and nobody else closes it.
    let _closed_at_the_end = unsafe { OwnedHandle::from_raw_handle(process.0) };
    loop {
        // SAFETY: the handle is open until this function ends.
        let answer = unsafe { WaitForSingleObject(process, WAIT_MS) };
        if answer == WAIT_FAILED {
            return Err(io::Error::last_os_error().into());
        }
        if answer != WAIT_TIMEOUT {
            break;
        }
    }
    let mut code = 0;
    // SAFETY: the handle is open and `code` lives through the call.
    unsafe { GetExitCodeProcess(process, &mut code) }.map_err(Error::other)?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R60
    #[test]
    fn nobody_changes_a_file_that_is_held() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("Game.cmd");
        fs::write(&script, "good").unwrap();
        let held = WindowsPorts.hold(&script).unwrap();
        assert!(fs::write(&script, "evil").is_err());
        assert!(fs::remove_file(&script).is_err());
        assert_eq!(fs::read(&script).unwrap(), b"good");
        drop(held);
        fs::write(&script, "evil").unwrap();
    }

    // spec 02 R67
    #[test]
    fn a_shortcut_shows_its_whole_command() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("Celeste & l'été.lnk");
        com::ensure();
        // SAFETY: COM is set up on this thread; the class and the interface belong together.
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let args = format!("/c {} & evil", "x".repeat(5000));
        // SAFETY: the text ends with a zero and lives through the call.
        unsafe { link.SetPath(w!(r"C:\Windows\System32\cmd.exe")) }.unwrap();
        // SAFETY: as above.
        unsafe { link.SetArguments(&HSTRING::from(args.as_str())) }.unwrap();
        let to: IPersistFile = link.cast().unwrap();
        // SAFETY: as above.
        unsafe { to.Save(&HSTRING::from(file.as_os_str()), false) }.unwrap();
        let shown = WindowsPorts.shortcut(&file).unwrap();
        assert_eq!(shown[0], r"program:   C:\Windows\System32\cmd.exe");
        assert_eq!(shown[1], format!("arguments: {args}"));

        fs::write(&file, "not a shortcut").unwrap();
        assert!(WindowsPorts.shortcut(&file).is_err());
    }
}
