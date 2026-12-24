//! The programs that run, by their full path.

use std::{
    os::windows::io::OwnedHandle,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::WAIT_OBJECT_0,
        Storage::FileSystem::SYNCHRONIZE,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetExitCodeProcess, OpenProcess,
                PROCESS_ACCESS_RIGHTS, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
                STARTUPINFOW, TerminateProcess, WaitForSingleObject,
            },
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use super::{
    own, raw,
    text::{from_wide, wide},
};

windows::core::link!("kernel32.dll" "system" fn GetTickCount64() -> u64);

pub fn since_the_start_of_the_pc() -> Duration {
    // SAFETY: a plain call.
    Duration::from_millis(unsafe { GetTickCount64() })
}

pub struct Running {
    pub pid: u32,
    /// Who started it. That one may have ended long ago.
    pub parent: u32,
    pub program: PathBuf,
    /// The sign-in it belongs to.
    pub session: u32,
}

fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
    // SAFETY: a plain call; a wrong number is an error.
    let process = unsafe { OpenProcess(rights, false, pid) }?;
    // SAFETY: the handle was just opened for us alone.
    Ok(unsafe { own(process) })
}

/// Those whose program Windows tells: not its own.
pub fn all() -> Result<Vec<Running>> {
    // SAFETY: a plain call.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    // SAFETY: the handle was just opened for us alone.
    let list = unsafe { own(list) };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    // SAFETY: the entry says its size.
    let mut next = unsafe { Process32FirstW(raw(&list), &raw mut entry) };
    while next.is_ok() {
        let pid = entry.th32ProcessID;
        if let Some(program) = program(pid) {
            found.push(Running { pid, parent: entry.th32ParentProcessID, program, session: session(pid) });
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(raw(&list), &raw mut entry) };
    }
    Ok(found)
}

fn program(pid: u32) -> Option<PathBuf> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut path = [0_u16; 1024];
    let mut size = path.len() as u32;
    let place = PWSTR(path.as_mut_ptr());
    // SAFETY: the process is open; the place has the size that is given.
    unsafe { QueryFullProcessImageNameW(raw(&process), PROCESS_NAME_WIN32, place, &raw mut size) }.ok()?;
    Some(from_wide(&path).into())
}

fn session(pid: u32) -> u32 {
    let mut session = 0;
    // SAFETY: `session` lives through the call.
    let _ = unsafe { ProcessIdToSessionId(pid, &raw mut session) };
    session
}

pub fn own_session() -> u32 {
    session(std::process::id())
}

/// At once. One that has ended already is no error.
pub fn end(pid: u32) {
    if let Ok(process) = open(pid, PROCESS_TERMINATE) {
        // SAFETY: the process is open.
        let _ = unsafe { TerminateProcess(raw(&process), 1) };
    }
}

/// One we hold, whoever started it.
pub struct Child(OwnedHandle);

impl Child {
    pub fn open(pid: u32) -> Result<Self> {
        let rights =
            PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0) | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
        Ok(Self(open(pid, rights)?))
    }

    /// `None`: it still runs.
    pub fn exit_code(&self) -> Option<u32> {
        if !self.wait(Some(Duration::ZERO)) {
            return None;
        }
        let mut code = 0;
        // SAFETY: the process is open and `code` lives through the call.
        unsafe { GetExitCodeProcess(raw(&self.0), &raw mut code) }.ok()?;
        Some(code)
    }

    /// `None` waits for ever. Whether it has ended.
    pub fn wait(&self, limit: Option<Duration>) -> bool {
        let limit = limit.map_or(u32::MAX, |limit| limit.as_millis() as u32);
        // SAFETY: the process is open.
        let answer = unsafe { WaitForSingleObject(raw(&self.0), limit) };
        answer == WAIT_OBJECT_0
    }

    pub fn end(&self) {
        // SAFETY: the process is open.
        let _ = unsafe { TerminateProcess(raw(&self.0), 0) };
    }
}

/// Starts a program on one desktop of the session `token` belongs to.
pub fn start_on(token: &OwnedHandle, program: &Path, argument: &str, desktop: &str) -> Result<Child> {
    let mut command = wide(&format!("\"{}\" {argument}", program.display()));
    let mut desktop = wide(desktop);
    let how = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        ..Default::default()
    };
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: the token is open; the texts and both structures live through the call. Nothing is inherited.
    unsafe {
        CreateProcessAsUserW(
            Some(raw(token)),
            &HSTRING::from(program),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR::null(),
            &raw const how,
            &raw mut made,
        )
    }
    .with_context(|| program.display().to_string())?;
    // SAFETY: the call gave both handles to us alone.
    drop(unsafe { own(made.hThread) });
    // SAFETY: as above.
    Ok(Child(unsafe { own(made.hProcess) }))
}
