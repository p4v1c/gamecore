//! Linux: a game is a process group, which this program is in, so nothing has to be brought in.

mod mirror;
mod xbox;

use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use rustix::process::{Signal, getuid, kill_process};

use super::processes::{every_row, signalled};
use crate::{Error, PadMirror, Result, Running, SessionTools};

#[derive(Default)]
pub struct LinuxSessionTools;

impl SessionTools for LinuxSessionTools {
    fn every_process(&self) -> Vec<Running> {
        let mine = getuid().as_raw();
        let of_mine = |pid: i32| fs::metadata(format!("/proc/{pid}")).is_ok_and(|entry| entry.uid() == mine);
        let rows = every_row().into_iter().filter(|row| !row.is_zombie && of_mine(row.pid));
        rows.filter_map(|row| {
            let line = fs::read(format!("/proc/{}/cmdline", row.pid)).ok()?;
            let args: Vec<String> = line
                .strip_suffix(&[0])
                .unwrap_or(&line)
                .split(|byte| *byte == 0)
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect();
            let name = args.first().map(|first| first.rsplit('/').next().unwrap_or_default().to_lowercase());
            Some(Running {
                pid: row.pid.try_into().ok()?,
                parent: row.parent.try_into().ok()?,
                born: row.start,
                name: name.unwrap_or_default(),
                path: PathBuf::new(),
                args,
            })
        })
        .collect()
    }

    fn own_processes(&self) -> Vec<Running> {
        Vec::new()
    }

    fn adopt(&self, _pids: &[u32]) -> Vec<u32> {
        Vec::new()
    }

    fn end(&self, pid: u32) {
        if let Some(pid) = i32::try_from(pid).ok().and_then(signalled) {
            let _ = kill_process(pid, Signal::KILL);
        }
    }

    fn open(&self, _target: &Path) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn mirror_pads(&self) -> Result<Option<PadMirror>> {
        mirror::start().map(Some)
    }
}
