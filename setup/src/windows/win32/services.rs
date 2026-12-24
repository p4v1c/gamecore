//! Services of Windows: asked, made, changed, removed.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::{
    Win32::{
        Foundation::{
            ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE,
            WIN32_ERROR,
        },
        System::Services::{
            ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW,
            DeleteService, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
            QueryServiceStatus, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT,
            SC_MANAGER_CREATE_SERVICE, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION,
            SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW,
            SERVICE_DISABLED, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW, SERVICE_NO_CHANGE,
            SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_TYPE, SERVICE_STATUS,
            SERVICE_STATUS_CURRENT_STATE, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, StartServiceW,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use crate::server::wait;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Automatic,
    Manual,
    Disabled,
}

impl Start {
    /// As PowerShell names them, which is how a record of the Python edition holds it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Manual => "Manual",
            Self::Disabled => "Disabled",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Automatic, Self::Manual, Self::Disabled].into_iter().find(|start| start.name() == name)
    }

    fn kind(self) -> SERVICE_START_TYPE {
        match self {
            Self::Automatic => SERVICE_AUTO_START,
            Self::Manual => SERVICE_DEMAND_START,
            Self::Disabled => SERVICE_DISABLED,
        }
    }
}

pub struct New<'a> {
    pub name: &'a str,
    pub shown: &'a str,
    pub description: &'a str,
    pub command: &'a str,
    pub start: Start,
    /// Of the services that start together. Empty: none.
    pub group: &'a str,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by us, and closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(rights: u32) -> Result<Handle> {
    // SAFETY: a plain call: this PC, and its usual list.
    Ok(Handle(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), rights) }?))
}

fn is(error: &windows::core::Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

fn open(name: &str, rights: u32) -> Result<Option<Handle>> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    // SAFETY: the manager is open and the name ends with a zero.
    match unsafe { OpenServiceW(manager.0, &HSTRING::from(name), rights) } {
        Ok(service) => Ok(Some(Handle(service))),
        Err(error) if is(&error, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(None),
        Err(error) => Err(error).with_context(|| format!("the service {name}")),
    }
}

fn state(service: &Handle) -> Result<SERVICE_STATUS_CURRENT_STATE> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open and `status` lives through the call.
    unsafe { QueryServiceStatus(service.0, &raw mut status) }?;
    Ok(status.dwCurrentState)
}

pub fn exists(name: &str) -> Result<bool> {
    Ok(open(name, SERVICE_QUERY_STATUS)?.is_some())
}

pub fn is_running(name: &str) -> Result<bool> {
    let Some(service) = open(name, SERVICE_QUERY_STATUS)? else { return Ok(false) };
    Ok(state(&service)? == SERVICE_RUNNING)
}

/// What starts it, and its command line. `None`: there is no such service.
pub fn config(name: &str) -> Result<Option<(Start, String)>> {
    let Some(service) = open(name, SERVICE_QUERY_CONFIG)? else { return Ok(None) };
    let mut size = 0;
    // SAFETY: without a place it only says the size. That is told as an error.
    let _ = unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut size) };
    let mut room = vec![0_u64; (size as usize).div_ceil(size_of::<u64>())];
    let place = room.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: the room has the size that was asked for, and the alignment of what it receives.
    unsafe { QueryServiceConfigW(service.0, Some(place), size, &raw mut size) }?;
    // SAFETY: just filled.
    let config = unsafe { place.read() };
    let start = match config.dwStartType {
        SERVICE_DEMAND_START => Start::Manual,
        SERVICE_DISABLED => Start::Disabled,
        _ => Start::Automatic,
    };
    // SAFETY: the text is in `room`, which lives on, and ends with a zero.
    let command = unsafe { config.lpBinaryPathName.to_string() }?;
    Ok(Some((start, command)))
}

pub fn create(new: &New) -> Result<()> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let group = HSTRING::from(new.group);
    // SAFETY: the manager is open and every text ends with a zero. No account: that of the system.
    let service = unsafe {
        CreateServiceW(
            manager.0,
            &HSTRING::from(new.name),
            &HSTRING::from(new.shown),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            new.start.kind(),
            SERVICE_ERROR_NORMAL,
            &HSTRING::from(new.command),
            &group,
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .with_context(|| format!("the service {} cannot be made", new.name))?;
    let service = Handle(service);
    let mut text = super::text::wide(new.description);
    let description = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
    // SAFETY: the service is open; this level takes this structure, whose text lives through the call.
    unsafe {
        ChangeServiceConfig2W(service.0, SERVICE_CONFIG_DESCRIPTION, Some((&raw const description).cast()))
    }?;
    Ok(())
}

/// How it starts, and its command line when one is given.
pub fn change(name: &str, start: Start, command: Option<&str>) -> Result<()> {
    let Some(service) = open(name, SERVICE_ALL_ACCESS)? else { bail!("there is no service {name}") };
    let command = command.map(HSTRING::from);
    let command = command.as_ref().map_or(PCWSTR::null(), |command| PCWSTR(command.as_ptr()));
    // SAFETY: the service is open; the text lives through the call, and what is not given stays as it is.
    unsafe {
        ChangeServiceConfigW(
            service.0,
            windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            start.kind(),
            windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
            command,
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .with_context(|| format!("the service {name} cannot be changed"))
}

/// Started again so long after a crash, for ever. `None`: left as it fell.
pub fn restart_after_a_crash(name: &str, delay: Option<Duration>) -> Result<()> {
    let Some(service) = open(name, SERVICE_ALL_ACCESS)? else { bail!("there is no service {name}") };
    let delay_ms = delay.map_or(0, |delay| delay.as_millis() as u32);
    let mut action = SC_ACTION { Type: SC_ACTION_RESTART, Delay: delay_ms };
    let recovery = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: if delay.is_some() { 86_400 } else { 0 },
        cActions: u32::from(delay.is_some()),
        // Not null: null would mean "as before".
        lpsaActions: &raw mut action,
        ..Default::default()
    };
    // SAFETY: the service is open; this level takes this structure, whose action lives through the call.
    unsafe {
        ChangeServiceConfig2W(service.0, SERVICE_CONFIG_FAILURE_ACTIONS, Some((&raw const recovery).cast()))
    }
    .with_context(|| format!("the recovery of the service {name}"))
}

/// `false`: there is none, or it is switched off, and asking again is no use.
pub fn start(name: &str) -> Result<bool> {
    let Some((start, _)) = config(name)? else { return Ok(false) };
    if start == Start::Disabled {
        return Ok(false);
    }
    let Some(service) = open(name, SERVICE_ALL_ACCESS)? else { return Ok(false) };
    // SAFETY: the service is open, and nothing is told to it.
    match unsafe { StartServiceW(service.0, None) } {
        Err(error) if !is(&error, ERROR_SERVICE_ALREADY_RUNNING) => {
            Err(error).with_context(|| format!("the service {name} does not start"))
        }
        _ => Ok(true),
    }
}

/// Comes back when it has ended. One that is not there has.
pub fn stop(name: &str, limit: Duration) -> Result<()> {
    let Some(service) = open(name, SERVICE_ALL_ACCESS)? else { return Ok(()) };
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open and `status` lives through the call.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &raw mut status) } {
        Err(error) if is(&error, ERROR_SERVICE_NOT_ACTIVE) => return Ok(()),
        // Starting, or stopping already: what counts is how it ends.
        _ => {}
    }
    if wait(limit, || state(&service).is_ok_and(|state| state == SERVICE_STOPPED)) {
        return Ok(());
    }
    bail!("the service {name} did not stop within {} s", limit.as_secs())
}

pub fn delete(name: &str) -> Result<()> {
    let Some(service) = open(name, SERVICE_ALL_ACCESS)? else { return Ok(()) };
    // SAFETY: the service is open.
    unsafe { DeleteService(service.0) }.with_context(|| format!("the service {name} cannot be removed"))
}
