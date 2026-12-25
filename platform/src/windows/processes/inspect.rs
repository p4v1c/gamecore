//! What can be asked about any process.

use std::{
    ffi::OsString,
    os::windows::{
        ffi::OsStringExt,
        io::{FromRawHandle, OwnedHandle},
    },
};

use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, NTSTATUS, UNICODE_STRING},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::{PWSTR, w},
};

use super::raw;

/// Of the clock of Windows, which starts in 1601, in tenths of microseconds.
const YEAR_1970: u64 = 116_444_736_000_000_000;
/// `ProcessCommandLineInformation`, since Windows 8.1.
const COMMAND_LINE: u32 = 60;
const LONGEST_COMMAND_LINE: usize = 64 * 1024;
const LONGEST_PATH: usize = 1024;

windows_core::link!("ntdll.dll" "system" fn NtQueryInformationProcess(process: HANDLE, kind: u32, answer: *mut core::ffi::c_void, size: u32, used: *mut u32) -> NTSTATUS);

pub fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
    // SAFETY: a plain call; a wrong pid is an error.
    let process = unsafe { OpenProcess(rights, false, pid) }?;
    // SAFETY: the handle was just opened, and nobody else closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(process.0) })
}

/// This boot's number, or nothing when Windows cannot say.
pub fn boot_id() -> String {
    let key = w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters");
    let (mut number, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: `number` is the 32-bit value asked for, and its size is given.
    let asked = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            w!("BootId"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&raw mut size),
        )
    };
    if asked.is_ok() { number.to_string() } else { String::new() }
}

/// Seconds since 1970, to the millisecond, as the Python edition writes them. Empty: no such process.
pub fn start_time(pid: u32) -> String {
    let Some(since) = created(pid) else { return String::new() };
    format!("{:.3}", since.saturating_sub(YEAR_1970) as f64 / 1e7)
}

/// On the clock of Windows.
pub fn created(pid: u32) -> Option<u64> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: the handle is open and the four places live through the call.
    unsafe { GetProcessTimes(raw(&process), created, ended, kernel, user) }.ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

/// Every process: its number and the name of its program, in lower case.
pub fn every_process() -> Vec<(u32, String)> {
    every_entry().into_iter().map(|entry| (entry.pid, entry.name)).collect()
}

pub struct Entry {
    pub pid: u32,
    pub parent: u32,
    /// In lower case.
    pub name: String,
}

pub fn every_entry() -> Vec<Entry> {
    // SAFETY: a plain call.
    let Ok(list) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    // SAFETY: the handle was just opened, and nobody else closes it.
    let list = unsafe { OwnedHandle::from_raw_handle(list.0) };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    // SAFETY: the entry says its size.
    let mut next = unsafe { Process32FirstW(raw(&list), &raw mut entry) };
    while next.is_ok() {
        found.push(Entry {
            pid: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            name: text(&entry.szExeFile).to_lowercase(),
        });
        // SAFETY: as above.
        next = unsafe { Process32NextW(raw(&list), &raw mut entry) };
    }
    found
}

/// The program of a process, in lower case: `steam.exe`. Empty when it is gone.
pub fn image_name(pid: u32) -> String {
    image_path(pid).to_lowercase().rsplit('\\').next().unwrap_or_default().to_owned()
}

/// Its whole path. Empty when it is gone.
pub fn image_path(pid: u32) -> String {
    let Ok(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return String::new() };
    let mut path = [0u16; LONGEST_PATH];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length go together.
    let asked = unsafe {
        QueryFullProcessImageNameW(
            raw(&process),
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut length,
        )
    };
    if asked.is_err() {
        return String::new();
    }
    text(&path)
}

/// `None`: it is gone, or will not say.
pub fn command_line(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    // Of a type that has the alignment of the structure it begins with.
    let mut answer = vec![0u64; LONGEST_COMMAND_LINE / size_of::<u64>()];
    let (size, mut used) = (LONGEST_COMMAND_LINE as u32, 0);
    // SAFETY: the buffer and its size go together.
    let asked = unsafe {
        NtQueryInformationProcess(
            raw(&process),
            COMMAND_LINE,
            answer.as_mut_ptr().cast(),
            size,
            &raw mut used,
        )
    };
    asked.ok().ok()?;
    // SAFETY: the answer begins with this structure, and the buffer is longer and aligned for it.
    let said = unsafe { answer.as_ptr().cast::<UNICODE_STRING>().read() };
    if said.Buffer.is_null() {
        return None;
    }
    // SAFETY: the text is inside `answer`, which lives on, and its length is in bytes.
    let letters = unsafe { std::slice::from_raw_parts(said.Buffer.0, usize::from(said.Length) / 2) };
    Some(String::from_utf16_lossy(letters))
}

/// The Windows session a process belongs to: 0 for the services.
pub fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: `session` lives through the call.
    unsafe { ProcessIdToSessionId(pid, &raw mut session) }.ok()?;
    Some(session)
}

pub fn own_session() -> Option<u32> {
    session_of(std::process::id())
}

fn text(letters: &[u16]) -> String {
    let end = letters.iter().position(|letter| *letter == 0).unwrap_or(letters.len());
    OsString::from_wide(letters.get(..end).unwrap_or_default()).to_string_lossy().into_owned()
}
