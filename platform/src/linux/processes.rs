//! Linux: a game is a process group of its own, and all that its processes started. Spec 05 §1.3, §1.10.

mod table;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use rustix::{
    io::Errno,
    process::{
        Resource, Rlimit, Signal, getpgrp, getrlimit, kill_process_group, setrlimit, setsid,
        test_kill_process_group,
    },
};

use super::{audio, game_windows, session};
use crate::{
    CloseHint, EnvChange, Launch, Processes, Result, SESSION_VARIABLE, SavedTree, SpawnError, Tree, ask,
};
use table::{Row, boot_id, family, has_variable, row};
pub(super) use table::{every_row, is_stopped, signalled};

/// Each pass catches what was started during the one before.
const PASSES: usize = 4;
/// For Flatpak to close the sandbox by itself.
const SANDBOX: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct LinuxProcesses;

impl Processes for LinuxProcesses {
    fn spawn(&self, launch: Launch) -> std::result::Result<Box<dyn Tree>, SpawnError> {
        let refused = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound => SpawnError::NotFound,
            io::ErrorKind::PermissionDenied => SpawnError::NotExecutable,
            _ => SpawnError::Other(error.to_string()),
        };
        let Launch { program, args, env, folder, log, sound_id, is_call, .. } = launch;
        let mut command = Command::new(&program);
        command.args(&args).stdin(Stdio::null());
        change_environment(&mut command, &env);
        command.envs(sound_id.iter().flat_map(|id| audio::name_for_sound(id)));
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        match log {
            Some(log) => command.stdout(log.try_clone().map_err(refused)?).stderr(log),
            None => command.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        let before_it_runs = move || {
            setsid()?;
            allow_real_time(is_call);
            Ok(())
        };
        // SAFETY: between fork and exec only system calls are made, which take no lock and no memory.
        unsafe { command.pre_exec(before_it_runs) };
        let mut child = command.spawn().map_err(refused)?;

        let group = i32::try_from(child.id()).map_err(|error| SpawnError::Other(error.to_string()))?;
        let session = env.set.iter().find(|(name, _)| name == SESSION_VARIABLE);
        let saved = SavedTree {
            pgid: Some(group),
            job: session.map(|(_, name)| name.to_string_lossy().into_owned()),
            boot_id: boot_id(),
            leader_start: start_of(group),
            pid: None,
        };
        // Somebody must ask about a child that ended, or its number stays taken and the game looks alive.
        // When the server ends first, the system does.
        thread::spawn(move || child.wait());
        Ok(Box::new(LinuxTree { group, saved, app_id: flatpak_app(&program, &args) }))
    }

    fn reopen(&self, saved: &SavedTree, command: &[OsString]) -> Option<Box<dyn Tree>> {
        let group = match saved.pgid {
            Some(group) => is_the_same(saved, group).then_some(group)?,
            None => group_of_session(saved.job.as_deref()?)?,
        };
        let (program, args) = command.split_first().map_or((OsStr::new(""), command), |(a, b)| (a, b));
        let app_id = flatpak_app(program.as_ref(), args);
        let saved = SavedTree {
            pgid: Some(group),
            job: saved.job.clone(),
            boot_id: boot_id(),
            leader_start: start_of(group),
            pid: None,
        };
        let tree = LinuxTree { group, saved, app_id };
        tree.is_alive().unwrap_or(false).then(|| Box::new(tree) as Box<dyn Tree>)
    }

    fn installed_memory(&self) -> Option<u64> {
        let info = fs::read_to_string("/proc/meminfo").ok()?;
        let line = info.lines().find_map(|line| line.strip_prefix("MemTotal:"))?;
        line.split_whitespace().next()?.parse::<u64>().ok().map(|kib| kib * 1024)
    }
}

/// `session.rs` gives the player's bus to every program we start; a game gets it the same way.
fn change_environment(command: &mut Command, env: &EnvChange) {
    for name in &env.remove {
        command.env_remove(name);
    }
    command.envs(env.set.iter().map(|(name, value)| (name, value)));
}

/// The unit of the server holds the right without using it (`LimitRTPRIO=0:20`). Only a call gets it: behind a
/// game busy on every core its threads would wait, and the voices break up. The game loses it for good.
fn allow_real_time(is_call: bool) {
    let most = getrlimit(Resource::Rtprio).maximum;
    let given = if is_call { most } else { Some(0) };
    // Lowering is never refused, and raising to the most neither.
    let _ = setrlimit(Resource::Rtprio, Rlimit { current: given, maximum: given });
}

/// Empty when there is no such process.
fn start_of(pid: i32) -> String {
    row(pid).map(|row| row.start.to_string()).unwrap_or_default()
}

/// A number alone may name any process after a restart of the PC, or once it was given again.
fn is_the_same(saved: &SavedTree, group: i32) -> bool {
    if saved.boot_id.is_empty() || saved.boot_id != boot_id() {
        return false;
    }
    if !saved.leader_start.is_empty() && saved.leader_start == start_of(group) {
        return true;
    }
    // The first process may have started the game and left: those that stay carry the session's name.
    let Some(name) = &saved.job else { return false };
    row(group).is_none()
        && every_row().iter().any(|row| row.group == group && has_variable(row.pid, &variable(name)))
}

/// The server was cut after the start and before it wrote the group: found by the name in its environment.
fn group_of_session(name: &str) -> Option<i32> {
    let variable = variable(name);
    let rows = every_row();
    let named = rows.iter().filter(|row| !row.is_zombie && has_variable(row.pid, &variable));
    named.min_by_key(|row| (row.start, row.pid)).map(|row| row.group)
}

fn variable(name: &str) -> OsString {
    OsString::from(format!("{SESSION_VARIABLE}={name}"))
}

/// The Flatpak app a command runs, which `flatpak kill` needs. Three shapes: `flatpak run [options] <id>`, a
/// launcher that holds that line, and a launcher with `--app-id <id>`.
fn flatpak_app(program: &std::path::Path, args: &[OsString]) -> Option<String> {
    let after_run = |args: &[OsString]| {
        let mut words = args.iter().skip_while(|word| *word != "run").skip(1);
        words.find(|word| !word.as_encoded_bytes().starts_with(b"-")).cloned()
    };
    let is_flatpak = |name: &OsStr| std::path::Path::new(name).file_name() == Some(OsStr::new("flatpak"));
    let found = if is_flatpak(program.as_os_str()) || args.first().is_some_and(|word| word == "run") {
        after_run(args)
    } else if let Some(at) = args.iter().position(|word| word == "--app-id") {
        args.get(at + 1).cloned()
    } else {
        let at = args.iter().position(|word| is_flatpak(word))?;
        after_run(args.get(at..)?)
    };
    found?.into_string().ok()
}

/// The inner groups first. One that has ended meanwhile, or that refuses, as a helper of another user does,
/// must not keep the game itself from being frozen or ended: only the game's own group must answer.
fn signal_groups(
    inner: &BTreeSet<i32>,
    own: i32,
    done: &mut BTreeSet<i32>,
    mut send: impl FnMut(i32) -> rustix::io::Result<()>,
) -> rustix::io::Result<()> {
    for group in inner.iter().copied().chain([own]) {
        if done.contains(&group) {
            continue;
        }
        match send(group) {
            Ok(()) => drop(done.insert(group)),
            Err(error) if group == own => return Err(error),
            Err(Errno::SRCH) => {}
            Err(error) => log::warn!("group {group} of the game refuses a signal: {error}"),
        }
    }
    Ok(())
}

struct LinuxTree {
    group: i32,
    saved: SavedTree,
    app_id: Option<String>,
}

impl LinuxTree {
    fn family(&self) -> Vec<Row> {
        family(&every_row(), self.group)
    }

    /// The groups of what the game started, without its own.
    fn inner_groups(&self) -> BTreeSet<i32> {
        let mine = getpgrp().as_raw_nonzero().get();
        let groups = self.family().into_iter().map(|row| row.group);
        groups.filter(|group| *group != self.group && *group != mine).collect()
    }

    fn signal(&self, signal: Signal, done: &mut BTreeSet<i32>) -> Result<()> {
        let send = |group| signalled(group).map_or(Ok(()), |group| kill_process_group(group, signal));
        Ok(signal_groups(&self.inner_groups(), self.group, done, send).map_err(io::Error::from)?)
    }

    fn signal_until_settled(&self, signal: Signal, done: &mut BTreeSet<i32>) -> Result<()> {
        for _ in 0..PASSES {
            let before = done.len();
            self.signal(signal, done)?;
            if done.len() == before {
                break;
            }
        }
        Ok(())
    }
}

impl Tree for LinuxTree {
    fn saved(&self) -> SavedTree {
        self.saved.clone()
    }

    fn is_alive(&self) -> Result<bool> {
        let Some(group) = signalled(self.group) else { return Ok(false) };
        match test_kill_process_group(group) {
            Ok(()) => {}
            Err(Errno::SRCH) => return Ok(false),
            Err(error) => return Err(io::Error::from(error).into()),
        }
        // What has ended still answers until its parent asked about it.
        let is_living = |row: &Row| row.group == self.group && !row.is_zombie;
        Ok(row(self.group).as_ref().is_some_and(is_living) || every_row().iter().any(is_living))
    }

    fn suspend(&self) -> Result<()> {
        let mut frozen = BTreeSet::new();
        self.signal_until_settled(Signal::STOP, &mut frozen).inspect_err(|_| {
            for group in frozen.into_iter().filter_map(signalled) {
                let _ = kill_process_group(group, Signal::CONT);
            }
        })
    }

    fn resume(&self) -> Result<()> {
        let inner = self.inner_groups().into_iter().filter_map(signalled);
        for group in inner {
            if let Err(error) = kill_process_group(group, Signal::CONT) {
                log::warn!("a group of the game was not thawed: {error}");
            }
        }
        let own = signalled(self.group).ok_or(Errno::SRCH).map_err(io::Error::from)?;
        Ok(kill_process_group(own, Signal::CONT).map_err(io::Error::from)?)
    }

    fn terminate(&self) -> Result<()> {
        if let Some(app_id) = &self.app_id
            && let Err(error) = ask(session::command("flatpak").args(["kill", app_id]), SANDBOX)
        {
            log::warn!("flatpak kill {app_id}: {error}");
        }
        for _ in 0..PASSES {
            match self.signal(Signal::KILL, &mut BTreeSet::new()) {
                Err(error) if self.is_alive()? => return Err(error),
                _ if self.family().is_empty() => break,
                _ => thread::sleep(Duration::from_millis(10)),
            }
        }
        Ok(())
    }

    fn ask_to_close(&self, how: CloseHint) -> Result<bool> {
        match how {
            CloseHint::EndSignal if !self.is_alive()? => Ok(false),
            CloseHint::EndSignal => self.signal(Signal::TERM, &mut BTreeSet::new()).map(|()| true),
            CloseHint::CloseWindow => game_windows::ask_to_close(&self.process_ids()),
        }
    }

    fn process_ids(&self) -> Vec<u32> {
        self.family().iter().filter_map(|row| u32::try_from(row.pid).ok()).collect()
    }
}
