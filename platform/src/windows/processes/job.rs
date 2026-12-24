//! The calls on a job.

use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows::{
    Win32::{
        Foundation::{
            DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, HANDLE,
            NTSTATUS,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
                JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList, OpenJobObjectW,
                QueryInformationJobObject, TerminateJobObject,
            },
            Threading::{GetCurrentProcess, PROCESS_DUP_HANDLE, PROCESS_SUSPEND_RESUME},
        },
    },
    core::HSTRING,
};

use super::{failed, inspect::open, raw};
use crate::{Error, Result};

/// `JOB_OBJECT_ALL_ACCESS` of winnt.h, which the crate leaves out.
const EVERY_RIGHT: u32 = 0x1F_003F;
const OUR_NAMES: &str = r"Local\GameCore-";
/// More than any game starts. A longer list is cut, never an error.
const MOST_PROCESSES: usize = 512;
/// Each pass catches what was started during the one before.
const PASSES: usize = 4;
/// What an ended game exits with, as on Linux.
const ENDED: u32 = 137;

windows_core::link!("ntdll.dll" "system" fn NtSuspendProcess(process: HANDLE) -> NTSTATUS);
windows_core::link!("ntdll.dll" "system" fn NtResumeProcess(process: HANDLE) -> NTSTATUS);

/// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for the list.
#[repr(C)]
struct ProcessList {
    assigned: u32,
    listed: u32,
    ids: [usize; MOST_PROCESSES],
}

pub struct Job(OwnedHandle);

impl Job {
    pub fn create(name: &str) -> windows::core::Result<Self> {
        // SAFETY: the name lives through the call.
        let job = unsafe { CreateJobObjectW(None, &HSTRING::from(name)) }?;
        // SAFETY: the handle was just made, and nobody else closes it.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(job.0) }))
    }

    /// `None`: it is gone, or its name is not one of ours.
    pub fn open(name: &str) -> Option<Self> {
        if !name.starts_with(OUR_NAMES) {
            return None;
        }
        // SAFETY: the name lives through the call.
        let job = unsafe { OpenJobObjectW(EVERY_RIGHT, false, &HSTRING::from(name)) }.ok()?;
        // SAFETY: the handle was just opened, and nobody else closes it.
        Some(Self(unsafe { OwnedHandle::from_raw_handle(job.0) }))
    }

    pub fn take(&self, process: &OwnedHandle) -> windows::core::Result<()> {
        // SAFETY: both handles are open.
        unsafe { AssignProcessToJobObject(raw(&self.0), raw(process)) }
    }

    /// Gives a process its own handle of the job, open for as long as it runs.
    pub fn hand_to(&self, pid: u32) -> windows::core::Result<()> {
        self.hand_to_process(&open(pid, PROCESS_DUP_HANDLE)?)
    }

    pub fn hand_to_process(&self, process: &OwnedHandle) -> windows::core::Result<()> {
        give(process, &self.0)
    }

    /// Processes that run or are frozen.
    pub fn living(&self) -> Result<u32> {
        let mut found = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let (kind, size) = (JobObjectBasicAccountingInformation, size_of_val(&found) as u32);
        // SAFETY: `found` is the structure of this question, and its size is given.
        unsafe { QueryInformationJobObject(Some(raw(&self.0)), kind, (&raw mut found).cast(), size, None) }
            .map_err(failed)?;
        Ok(found.ActiveProcesses)
    }

    pub fn process_ids(&self) -> Vec<u32> {
        let mut list = ProcessList { assigned: 0, listed: 0, ids: [0; MOST_PROCESSES] };
        let (kind, size) = (JobObjectBasicProcessIdList, size_of::<ProcessList>() as u32);
        // SAFETY: `list` is laid out as this question fills it, and its size is given.
        let asked = unsafe {
            QueryInformationJobObject(Some(raw(&self.0)), kind, (&raw mut list).cast(), size, None)
        };
        // Too many still fills the list up to its end.
        if asked.is_err_and(|error| error.code() != ERROR_MORE_DATA.to_hresult()) {
            return Vec::new();
        }
        list.ids.iter().take(list.listed as usize).filter_map(|id| u32::try_from(*id).ok()).collect()
    }

    /// All or nothing.
    pub fn suspend(&self) -> Result<()> {
        let mut frozen = Vec::new();
        for _ in 0..PASSES {
            let fresh: Vec<_> = self.process_ids().into_iter().filter(|pid| !frozen.contains(pid)).collect();
            if fresh.is_empty() {
                break;
            }
            for pid in fresh {
                match ask(pid, NtSuspendProcess) {
                    Ok(true) => frozen.push(pid),
                    Ok(false) => {}
                    Err(error) => {
                        for pid in frozen {
                            let _ = ask(pid, NtResumeProcess);
                        }
                        return Err(error);
                    }
                }
            }
        }
        if frozen.is_empty() { Err(Error::other("no process is left to freeze")) } else { Ok(()) }
    }

    /// Goes on after one that refuses, so that as much as can be runs again.
    pub fn resume(&self) -> Result<()> {
        let (mut thawed, mut refused) = (0, None);
        for pid in self.process_ids() {
            match ask(pid, NtResumeProcess) {
                Ok(is_done) => thawed += usize::from(is_done),
                Err(error) => refused = Some(error),
            }
        }
        match refused {
            Some(error) => Err(error),
            None if thawed == 0 => Err(Error::other("no process is left to wake")),
            None => Ok(()),
        }
    }

    pub fn terminate(&self) -> Result<()> {
        // SAFETY: the handle is open with every right.
        unsafe { TerminateJobObject(raw(&self.0), ENDED) }.map_err(failed)
    }
}

/// Copies one of our handles into a process.
pub fn give(process: &OwnedHandle, handle: &OwnedHandle) -> windows::core::Result<()> {
    // SAFETY: gives a constant, nothing to close.
    let this = unsafe { GetCurrentProcess() };
    let mut theirs = HANDLE::default();
    // SAFETY: the three handles are open and `theirs` lives through the call. The copy is the process's own.
    unsafe {
        DuplicateHandle(this, raw(handle), raw(process), &raw mut theirs, 0, false, DUPLICATE_SAME_ACCESS)
    }
}

pub fn wake(process: &OwnedHandle) -> windows::core::Result<()> {
    // SAFETY: the handle is open.
    unsafe { NtResumeProcess(raw(process)) }.ok()
}

/// `false`: that process has just ended.
fn ask(pid: u32, call: unsafe extern "system" fn(HANDLE) -> NTSTATUS) -> Result<bool> {
    let process = match open(pid, PROCESS_SUSPEND_RESUME) {
        Ok(process) => process,
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
        Err(error) => return Err(failed(error)),
    };
    // SAFETY: the handle is open with the right these calls need.
    unsafe { call(raw(&process)) }.ok().map(|()| true).map_err(failed)
}
