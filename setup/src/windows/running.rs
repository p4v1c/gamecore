//! What runs from the program folder.

use std::{path::Path, time::Duration};

use anyhow::{Result, bail};

use super::win32::processes::{self, Running};
use crate::server::wait;

const LIMIT: Duration = Duration::from_secs(30);
/// The supervisors, of this edition and of the Python one: they start the others again.
const SUPERVISORS: [&str; 2] = ["gamecore-session.exe", "pythonw.exe"];
const INSTALLER: &str = "gamecore-setup.exe";

pub fn is_in(root: &Path, program: &Path) -> bool {
    let (root, program) = (root.to_string_lossy().to_lowercase(), program.to_string_lossy().to_lowercase());
    program.strip_prefix(root.trim_end_matches('\\')).is_some_and(|rest| rest.starts_with('\\'))
}

fn is_named(process: &Running, names: &[&str]) -> bool {
    let name = process.program.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    names.contains(&name.as_str())
}

/// Not this program: it may be the installer of the folder itself.
fn of(root: &Path) -> Result<Vec<Running>> {
    let mut all = processes::all()?;
    all.retain(|process| process.pid != std::process::id() && is_in(root, &process.program));
    Ok(all)
}

/// Ends them for good. Nothing of the folder is open when this comes back.
///
/// By force: a kiosk window that is asked to close draws itself again instead.
pub fn end_all(root: &Path) -> Result<()> {
    let is_done = wait(LIMIT, || {
        let Ok(mut left) = of(root) else { return false };
        left.sort_by_key(|process| !is_named(process, &SUPERVISORS));
        for process in &left {
            log::info!("ending {} ({})", process.program.display(), process.pid);
            processes::end(process.pid);
        }
        left.is_empty()
    });
    if !is_done {
        let left: Vec<_> = of(root)?.iter().map(|process| process.program.display().to_string()).collect();
        bail!("still running after {} s: {}", LIMIT.as_secs(), left.join(", "));
    }
    Ok(())
}

/// Whether the interface shows a window. `None`: it does not run in this sign-in, so nobody can tell from here.
pub fn shows(root: &Path) -> Option<bool> {
    let shell = root.join(r"shell\GameCore.exe");
    let here = processes::own_session();
    let all = processes::all().ok()?;
    let shells: Vec<_> = all.iter().filter(|process| is_in(&shell, &process.program.join("x"))).collect();
    if !shells.is_empty() && shells.iter().all(|process| process.session != here) {
        return None;
    }
    let pids: Vec<_> = shells.iter().map(|process| process.pid).collect();
    Some(super::win32::screen::has_window(&pids))
}

/// Of `all`, `first` and what it started, but for an installer at work and what that one started: an update that
/// was asked for just before GameCore was closed goes on.
fn tree(all: &[Running], first: u32) -> Vec<u32> {
    let mut found = vec![first];
    let mut at = 0;
    while let Some(parent) = found.get(at).copied() {
        at += 1;
        let children = all.iter().filter(|it| it.parent == parent && !is_named(it, &[INSTALLER]));
        for child in children.map(|it| it.pid) {
            if !found.contains(&child) {
                found.push(child);
            }
        }
    }
    found
}

pub fn end_tree(first: u32) {
    for pid in tree(&processes::all().unwrap_or_default(), first) {
        processes::end(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_in_the_folder_is_ours() {
        let root = Path::new(r"C:\Program Files\GameCore");
        assert!(is_in(root, Path::new(r"c:\program files\gamecore\bin\gamecore.exe")));
        assert!(!is_in(root, Path::new(r"C:\Program Files\GameCore Curtain\gamecore-session.exe")));
        assert!(!is_in(root, Path::new(r"C:\Windows\explorer.exe")));
    }

    #[test]
    fn an_update_at_work_outlives_the_application() {
        let process = |pid, parent, name: &str| Running {
            pid,
            parent,
            program: Path::new(r"C:\G\bin").join(name),
            session: 1,
        };
        let all = [
            process(10, 1, "gamecore.exe"),
            process(11, 10, "ffmpeg.exe"),
            process(12, 11, "helper.exe"),
            process(20, 10, INSTALLER),
            process(21, 20, "curl.exe"),
            process(30, 2, "other.exe"),
        ];
        assert_eq!(tree(&all, 10), [10, 11, 12]);
    }

    #[test]
    fn this_very_program_is_seen_and_never_ended() {
        let own = std::env::current_exe().unwrap();
        let all = processes::all().unwrap();
        assert!(all.iter().any(|it| it.pid == std::process::id()));
        assert!(of(own.parent().unwrap()).unwrap().iter().all(|it| it.pid != std::process::id()));
    }
}
