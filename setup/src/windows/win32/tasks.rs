//! Tasks of the Task Scheduler, by their full path: `\GameCore\Session`. A task goes in and out as its XML.

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            TaskScheduler::{
                IRegisteredTask, ITaskService, TASK_CREATE_OR_UPDATE, TASK_ENUM_HIDDEN, TASK_LOGON_NONE,
                TASK_STATE_RUNNING, TaskScheduler,
            },
            Variant::VARIANT,
        },
    },
    core::BSTR,
};

/// The list of access rights alone.
const DACL: i32 = 4;

fn service() -> Result<ITaskService> {
    super::ensure_com();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let service: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }?;
    let here = VARIANT::default();
    // SAFETY: empty values mean this PC and this account.
    unsafe { service.Connect(&here, &here, &here, &here) }.context("the Task Scheduler does not answer")?;
    Ok(service)
}

fn found<T>(answer: windows::core::Result<T>) -> windows::core::Result<Option<T>> {
    let is_missing =
        |code| code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult();
    match answer {
        Ok(found) => Ok(Some(found)),
        Err(error) if is_missing(error.code()) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `\GameCore\Session` is `Session` of `\GameCore`.
fn split(path: &str) -> (&str, &str) {
    match path.rsplit_once('\\') {
        Some(("", name)) => ("\\", name),
        Some(parts) => parts,
        None => ("\\", path),
    }
}

fn task(path: &str) -> Result<Option<IRegisteredTask>> {
    let service = service()?;
    let (folder, name) = split(path);
    // SAFETY: the service is live and the text outlives the call.
    let folder = found(unsafe { service.GetFolder(&BSTR::from(folder)) }).with_context(|| path.to_owned())?;
    let Some(folder) = folder else { return Ok(None) };
    // SAFETY: the folder is live and the text outlives the call.
    found(unsafe { folder.GetTask(&BSTR::from(name)) }).with_context(|| path.to_owned())
}

/// `None`: no such task.
pub fn definition(path: &str) -> Result<Option<String>> {
    let Some(task) = task(path)? else { return Ok(None) };
    // SAFETY: the task is live.
    Ok(Some(String::from_utf16_lossy(&unsafe { task.Xml() }.with_context(|| path.to_owned())?)))
}

/// Makes it, or takes the place of the one that is there. Its account is in the XML.
pub fn register(path: &str, xml: &str) -> Result<()> {
    let service = service()?;
    let (folder, name) = split(path);
    // SAFETY: the service is live and the text outlives the call.
    let root = unsafe { service.GetFolder(&BSTR::from("\\")) }?;
    // SAFETY: as above.
    let known = found(unsafe { service.GetFolder(&BSTR::from(folder)) })?;
    let folder = match known {
        Some(folder) => folder,
        // SAFETY: the folder is live; an empty value means the rights of the one above.
        None => unsafe { root.CreateFolder(&BSTR::from(folder), &VARIANT::default()) }?,
    };
    let none = VARIANT::default();
    // SAFETY: the folder is live and the texts outlive the call. No password: a task of an account that is
    // signed in, or of the system, needs none.
    unsafe {
        folder.RegisterTask(
            &BSTR::from(name),
            &BSTR::from(xml),
            TASK_CREATE_OR_UPDATE.0,
            &none,
            &none,
            TASK_LOGON_NONE,
            &none,
        )
    }
    .with_context(|| format!("the task {path} cannot be made"))?;
    Ok(())
}

/// `false`: there is none.
pub fn run(path: &str) -> Result<bool> {
    let Some(task) = task(path)? else { return Ok(false) };
    // SAFETY: the task is live; an empty value means no argument.
    unsafe { task.Run(&VARIANT::default()) }.with_context(|| format!("the task {path} does not start"))?;
    Ok(true)
}

pub fn is_running(path: &str) -> Result<bool> {
    let Some(task) = task(path)? else { return Ok(false) };
    // SAFETY: the task is live.
    Ok(unsafe { task.State() }? == TASK_STATE_RUNNING)
}

/// Ends what it runs.
pub fn stop(path: &str) -> Result<()> {
    let Some(task) = task(path)? else { return Ok(()) };
    // SAFETY: the task is live; no flag exists yet.
    unsafe { task.Stop(0) }.with_context(|| format!("the task {path} does not stop"))
}

pub fn delete(path: &str) -> Result<()> {
    let service = service()?;
    let (folder, name) = split(path);
    // SAFETY: the service is live and the text outlives the call.
    let Some(folder) = found(unsafe { service.GetFolder(&BSTR::from(folder)) })? else { return Ok(()) };
    // SAFETY: the folder is live and the text outlives the call.
    let deleted = found(unsafe { folder.DeleteTask(&BSTR::from(name), 0) });
    deleted.with_context(|| format!("the task {path} cannot be removed"))?;
    Ok(())
}

/// Only when nothing is in it.
pub fn delete_folder(path: &str) -> Result<()> {
    let service = service()?;
    let (above, name) = split(path);
    // SAFETY: the service is live and the text outlives the call.
    let Some(above) = found(unsafe { service.GetFolder(&BSTR::from(above)) })? else { return Ok(()) };
    // SAFETY: the folder is live and the text outlives the call.
    found(unsafe { above.DeleteFolder(&BSTR::from(name), 0) }).with_context(|| path.to_owned())?;
    Ok(())
}

/// The full paths of the tasks of a folder.
pub fn list(folder: &str) -> Result<Vec<String>> {
    let service = service()?;
    // SAFETY: the service is live and the text outlives the call.
    let Some(folder) = found(unsafe { service.GetFolder(&BSTR::from(folder)) })? else { return Ok(vec![]) };
    // SAFETY: the folder is live.
    let tasks = unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0) }?;
    // SAFETY: the list is live.
    let count = unsafe { tasks.Count() }?;
    let mut paths = Vec::new();
    // It counts from one.
    for at in 1..=count {
        // SAFETY: the list is live and has that many.
        let task = unsafe { tasks.get_Item(&VARIANT::from(at)) }?;
        // SAFETY: the task is live.
        paths.push(String::from_utf16_lossy(&unsafe { task.Path() }?));
    }
    Ok(paths)
}

/// Who may do what with the task, in the language of security descriptors.
pub fn access(path: &str) -> Result<Option<String>> {
    let Some(task) = task(path)? else { return Ok(None) };
    // SAFETY: the task is live.
    let access = unsafe { task.GetSecurityDescriptor(DACL) }.with_context(|| path.to_owned())?;
    Ok(Some(String::from_utf16_lossy(&access)))
}

pub fn set_access(path: &str, access: &str) -> Result<()> {
    let Some(task) = task(path)? else { anyhow::bail!("there is no task {path}") };
    // SAFETY: the task is live and the text outlives the call.
    unsafe { task.SetSecurityDescriptor(&BSTR::from(access), 0) }.with_context(|| path.to_owned())
}
