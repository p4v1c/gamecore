//! What Windows does for its own desktop: ask for rights, open an address, write a shortcut.

use std::{
    os::windows::io::OwnedHandle,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile},
            Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{
                FOLDERID_Public, FOLDERID_PublicDesktop, FOLDERID_System, IShellLinkW, KF_FLAG_DEFAULT,
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
                ShellExecuteExW, ShellLink,
            },
            WindowsAndMessaging::{
                IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MessageBoxW,
                SW_SHOWNORMAL,
            },
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, w},
};

use super::{own, raw};

windows::core::link!("kernel32.dll" "system" fn FreeConsole() -> BOOL);

/// `C:\Windows\System32`.
pub fn system_folder() -> PathBuf {
    known_folder(&FOLDERID_System).unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"))
}

/// The desktop of every account.
pub fn public_desktop() -> PathBuf {
    known_folder(&FOLDERID_PublicDesktop)
        .or_else(|| known_folder(&FOLDERID_Public).map(|public| public.join("Desktop")))
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public\Desktop"))
}

fn known_folder(which: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: a plain call; what it gives is given back below.
    let path = unsafe { SHGetKnownFolderPath(which, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: just given, with a zero at its end.
    let found = unsafe { path.to_string() };
    // SAFETY: given by the call above, read already, and given back once.
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    found.ok().map(PathBuf::from)
}

fn execute(what: &str, verb: PCWSTR, arguments: &str, folder: Option<&Path>) -> Result<SHELLEXECUTEINFOW> {
    let (file, arguments) = (HSTRING::from(what), HSTRING::from(arguments));
    let folder = folder.map(HSTRING::from);
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the structure says its size, and its texts live through the call.
    unsafe { ShellExecuteExW(&raw mut how) }.with_context(|| what.to_owned())?;
    Ok(how)
}

/// An address Windows has a program for: `windowsdefender://threatsettings`.
pub fn open(address: &str) -> Result<()> {
    let opened = execute(address, w!("open"), "", None)?;
    drop(process(opened.hProcess));
    Ok(())
}

fn process(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: `SEE_MASK_NOCLOSEPROCESS` gives it to us alone.
    (!handle.is_invalid()).then(|| unsafe { own(handle) })
}

/// Windows asks its question, then the program runs with every right. Its exit code.
pub fn run_as_administrator(program: &Path, arguments: &str) -> Result<u32> {
    let folder = system_folder();
    let started = execute(&program.to_string_lossy(), w!("runas"), arguments, Some(&folder))?;
    let process = process(started.hProcess).context("Windows started nothing")?;
    // SAFETY: the process is open.
    unsafe { WaitForSingleObject(raw(&process), INFINITE) };
    let mut code = 0;
    // SAFETY: the process is open and `code` lives through the call.
    unsafe { GetExitCodeProcess(raw(&process), &raw mut code) }?;
    Ok(code)
}

/// A question with "No" chosen first.
pub fn asks_yes(question: &str) -> bool {
    let kind = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2;
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(question), w!("GameCore"), kind) == IDYES }
}

/// The window of a console program. It closes when nobody else is in it.
pub fn close_console() {
    // SAFETY: a plain call.
    let _ = unsafe { FreeConsole() };
}

/// Waits for the answer: somebody has just asked for this at the PC.
pub fn tell(text: &str) {
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("GameCore"), MB_OK | MB_ICONINFORMATION) };
}

pub struct Shortcut<'a> {
    pub target: &'a Path,
    pub arguments: &'a str,
    pub folder: &'a Path,
    pub icon: &'a Path,
    pub description: &'a str,
}

pub fn write_shortcut(path: &Path, shortcut: &Shortcut) -> Result<()> {
    super::ensure_com();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the link is live and the text outlives the call, here and below.
    unsafe { link.SetPath(&HSTRING::from(shortcut.target)) }?;
    // SAFETY: as above.
    unsafe { link.SetArguments(&HSTRING::from(shortcut.arguments)) }?;
    // SAFETY: as above.
    unsafe { link.SetWorkingDirectory(&HSTRING::from(shortcut.folder)) }?;
    // SAFETY: as above.
    unsafe { link.SetIconLocation(&HSTRING::from(shortcut.icon), 0) }?;
    // SAFETY: as above.
    unsafe { link.SetDescription(&HSTRING::from(shortcut.description)) }?;
    let file: IPersistFile = link.cast()?;
    // SAFETY: as above.
    unsafe { file.Save(&HSTRING::from(path), true) }.with_context(|| path.display().to_string())
}

/// For what runs until then: Windows deletes it at its next start. A folder must be empty by then.
pub fn delete_at_next_start(path: &Path) -> Result<()> {
    // SAFETY: the text outlives the call; no new name means that it goes.
    unsafe { MoveFileExW(&HSTRING::from(path), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }
        .with_context(|| path.display().to_string())
}
