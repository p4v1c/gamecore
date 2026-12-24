//! `CreateProcessW`, with our rights or with the player's.

use std::{
    fs::{File, OpenOptions},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
};

use windows::{
    Win32::{
        Foundation::{
            DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HANDLE_FLAG_INHERIT,
            SetHandleInformation,
        },
        System::Threading::{
            CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
            CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, PROCESS_INFORMATION,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use super::{
    command,
    job::{self, Job},
    raw, refused,
    unelevated::{self, Shell},
};
use crate::{Launch, SpawnError};

/// What a program we end before it ran exits with.
const NEVER_RAN: u32 = 1;

struct Started {
    pid: u32,
    process: OwnedHandle,
    thread: OwnedHandle,
}

/// Starts the program inside the job and gives its pid. `script` is held open by the program too.
pub fn start(launch: &Launch, job: &Job, script: Option<&OwnedHandle>) -> Result<u32, SpawnError> {
    let shell = match launch.as_user && unelevated::is_needed() {
        true => Some(Shell::find().ok_or(SpawnError::NoShell)?),
        false => None,
    };
    let started = create(launch, shell.as_ref()).map_err(refused)?;
    let ready = (|| {
        if let Some(shell) = &shell {
            shell.give_ownership(&started.process, &started.thread)?;
        }
        job.take(&started.process)?;
        // The name of a job dies with its last handle: without this one, a server that restarts closes the
        // only one and never finds its game again.
        job.hand_to_process(&started.process)?;
        if let Some(script) = script {
            job::give(&started.process, script)?;
        }
        job::wake(&started.process)
    })();
    if let Err(error) = ready {
        // SAFETY: the handle is the one CreateProcessW gave, with every right. It has not run yet.
        let _ = unsafe { TerminateProcess(raw(&started.process), NEVER_RAN) };
        return Err(refused(error));
    }
    Ok(started.pid)
}

/// Suspended.
fn create(launch: &Launch, shell: Option<&Shell>) -> windows::core::Result<Started> {
    let variables = command::own_variables(&launch.env);
    let variables = match shell {
        Some(shell) => command::told(shell.variables()?, variables),
        None => variables,
    };
    let block = command::block(&variables);
    let mut line = command::line(&launch.program, &launch.args);
    let folder = launch.folder.as_deref().or_else(|| launch.program.parent()).filter(|path| path.is_dir());
    let folder = folder.map(|path| HSTRING::from(path.as_os_str()));
    let output = Output::new(launch.log.as_ref(), shell)?;

    let handles = [output.handle];
    let parent = shell.map(|shell| raw(&shell.process));
    let attributes = Attributes::new(&handles, parent.as_ref())?;
    let mut info = STARTUPINFOEXW { lpAttributeList: attributes.list(), ..STARTUPINFOEXW::default() };
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdOutput = output.handle;
    info.StartupInfo.hStdError = output.handle;
    // Its own group: a Ctrl+C where the server runs never reaches the game. No window: a program of the
    // console would open a black one over the TV.
    let flags = CREATE_SUSPENDED
        | CREATE_NEW_PROCESS_GROUP
        | CREATE_NO_WINDOW
        | CREATE_UNICODE_ENVIRONMENT
        | EXTENDED_STARTUPINFO_PRESENT;
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: the line ends with a zero and may be written to, the block ends with two, and all of it, with
    // the attributes and what they point to, lives through the call.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            flags,
            Some(block.as_ptr().cast()),
            folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
            (&raw const info).cast(),
            &raw mut made,
        )
    }?;
    // SAFETY: the call gave this handle to us alone.
    let process = unsafe { OwnedHandle::from_raw_handle(made.hProcess.0) };
    // SAFETY: the same.
    let thread = unsafe { OwnedHandle::from_raw_handle(made.hThread.0) };
    Ok(Started { pid: made.dwProcessId, process, thread })
}

/// Where the program writes: a handle its parent can pass on.
struct Output<'a> {
    handle: HANDLE,
    /// It is in the shell, which is the parent, until the program has it.
    lent_to: Option<&'a Shell>,
    _file: File,
}

impl<'a> Output<'a> {
    fn new(log: Option<&File>, shell: Option<&'a Shell>) -> windows::core::Result<Self> {
        let nowhere = || OpenOptions::new().write(true).open(Path::new("NUL"));
        let file = log.map_or_else(nowhere, File::try_clone)?;
        let ours = HANDLE(file.as_raw_handle());
        let Some(shell) = shell else {
            // SAFETY: the handle is open.
            unsafe { SetHandleInformation(ours, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }?;
            return Ok(Self { handle: ours, lent_to: None, _file: file });
        };
        // SAFETY: gives a constant, nothing to close.
        let this = unsafe { GetCurrentProcess() };
        let mut theirs = HANDLE::default();
        // SAFETY: the handles are open and `theirs` lives through the call.
        unsafe {
            DuplicateHandle(this, ours, raw(&shell.process), &raw mut theirs, 0, true, DUPLICATE_SAME_ACCESS)
        }?;
        Ok(Self { handle: theirs, lent_to: Some(shell), _file: file })
    }
}

impl Drop for Output<'_> {
    fn drop(&mut self) {
        let Some(shell) = self.lent_to else { return };
        // SAFETY: closes, inside the shell, the copy `new` put there. No place is needed for a copy of it.
        let _ = unsafe {
            DuplicateHandle(
                raw(&shell.process),
                self.handle,
                HANDLE::default(),
                std::ptr::null_mut(),
                0,
                false,
                DUPLICATE_CLOSE_SOURCE,
            )
        };
    }
}

/// The list that names the one handle the program inherits, and its parent.
struct Attributes<'a> {
    room: Vec<u64>,
    _values: (&'a [HANDLE], Option<&'a HANDLE>),
}

impl<'a> Attributes<'a> {
    fn new(handles: &'a [HANDLE], parent: Option<&'a HANDLE>) -> windows::core::Result<Self> {
        let count = 1 + u32::from(parent.is_some());
        let mut size = 0;
        // SAFETY: without a list it only says the size. That is told as an error.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &raw mut size) };
        let mut room = vec![0u64; size.div_ceil(size_of::<u64>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
        // SAFETY: the room has the size that was asked for.
        unsafe { InitializeProcThreadAttributeList(Some(list), count, None, &raw mut size) }?;
        let made = Self { room, _values: (handles, parent) };
        let set = |attribute: u32, value: *const HANDLE, size: usize| {
            // SAFETY: the values outlive the list, as `'a` says.
            unsafe {
                UpdateProcThreadAttribute(list, 0, attribute as usize, Some(value.cast()), size, None, None)
            }
        };
        set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_ptr(), size_of_val(handles))?;
        if let Some(parent) = parent {
            set(PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, parent, size_of::<HANDLE>())?;
        }
        Ok(made)
    }

    fn list(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.room.as_ptr().cast_mut().cast())
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: the list was made by `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}
