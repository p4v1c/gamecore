//! Linux: DPMS, and the idle timers of the X server and of the desktop.
//!
//! Nothing here sees a pad: libinput and the X server both leave joysticks alone. So the timers are stopped,
//! and the desktop is told that somebody is there.

mod governor;
mod kde;
mod link;
mod x_timers;

use std::{
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::{desktop_access::LinuxDesktopAccess, session};
use crate::{DesktopAccess, Error, IdleTimers, PowerPlan, Result, Screen, ask};

/// They answer in some milliseconds, or never when the screen is changing its mode.
const LIMIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 5 });
/// What a program says when it did nothing and still ends with 0: `xset dpms` on XWayland does.
const DID_NOTHING: [&str; 2] = ["does not have extension", "unknown option"];

#[derive(Default)]
pub struct LinuxScreen {
    are_x_timers_held: AtomicBool,
}

impl Screen for LinuxScreen {
    fn turn(&self, on: bool) -> Result<()> {
        let word = if on { "on" } else { "off" };
        let xset = || run(x_command("xset").args(["dpms", "force", word])).map(|_| ());
        first_that_works(turn_by_kscreen(word), xset)
    }

    fn signal_activity(&self) -> Result<()> {
        let told = kde::tell_somebody_is_there(LIMIT);
        if self.are_x_timers_held.load(Ordering::Relaxed) {
            // Nothing is left that would darken the screen in GameCore's own session, where nobody listens.
            return Ok(());
        }
        run(x_command("xset").args(["s", "reset"])).map(|_| ()).or(told)
    }

    fn idle_timers(&self) -> Result<Option<IdleTimers>> {
        kde::read_timer()
    }

    fn never_idle(&self) -> IdleTimers {
        kde::never()
    }

    fn set_idle_timers(&self, timers: &IdleTimers) -> Result<()> {
        kde::write_timer(timers)
    }

    fn hold_x_timers(&self) -> Result<()> {
        let held = x_timers::hold(|args| run(x_command("xset").args(args)));
        self.are_x_timers_held.store(held.is_ok(), Ordering::Relaxed);
        held
    }

    fn power_plan(&self) -> Result<Option<String>> {
        Ok(None)
    }

    fn choose_power_plan(&self, plan: &PowerPlan) -> Result<()> {
        governor::choose(Path::new(governor::FOLDER), plan, |program, args| {
            run(session::command(program).args(args)).map(|_| ())
        })
    }

    fn wait_until_lit(&self, limit: Duration) -> bool {
        link::wait_until_lit(Path::new(link::CONNECTORS), limit)
    }
}

/// `None`: this is no session of KDE on Wayland, where only its own program reaches the screen. One that hung is
/// asked again the next time: it does so while the TV changes its mode, and nothing else can light it.
fn turn_by_kscreen(word: &str) -> Option<Result<()>> {
    match run(kde::wayland_command("kscreen-doctor")?.args(["--dpms", word])) {
        Err(Error::Unavailable) => None,
        answer => Some(answer.map(|_| ())),
    }
}

/// `kscreen`: `None` where there is no such session.
fn first_that_works(kscreen: Option<Result<()>>, xset: impl FnOnce() -> Result<()>) -> Result<()> {
    match kscreen {
        None => xset(),
        Some(Ok(())) => Ok(()),
        Some(Err(error)) => {
            log::warn!("kscreen-doctor: {error}; xset is asked");
            xset()
        }
    }
}

/// A program that talks to the X server of the TV, which the server's own unit knows nothing about.
fn x_command(program: &str) -> Command {
    let mut command = session::command(program);
    let env = LinuxDesktopAccess.child_env();
    env.remove.iter().for_each(|name| {
        command.env_remove(name);
    });
    command.envs(env.set);
    command
}

/// Gives what it printed.
fn run(command: &mut Command) -> Result<String> {
    let answer = ask(command, LIMIT)?;
    if answer.is_success() && !did_nothing(&answer.stdout) && !did_nothing(&answer.stderr) {
        return Ok(answer.stdout);
    }
    if answer.complaint().contains("unable to open display") {
        return Err(Error::NoDisplay);
    }
    let first_line = answer.complaint().lines().next().unwrap_or_default().to_owned();
    Err(Error::other(format!("{}: {first_line}", command.get_program().display())))
}

fn did_nothing(words: &str) -> bool {
    DID_NOTHING.iter().any(|refusal| words.contains(refusal))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::{fs::PermissionsExt, net::UnixListener},
    };

    use super::*;

    fn shell(script: &str) -> Result<String> {
        run(Command::new("/bin/sh").args(["-c", script]))
    }

    // spec 08 R9
    #[test]
    fn a_program_that_ends_well_and_did_nothing_has_failed() {
        let refusal = "server does not have extension for dpms option\nxset:  unknown option force\n";
        assert!(shell(&format!("printf '%s' '{refusal}' >&2")).is_err());
        assert!(shell(&format!("printf '%s' '{refusal}'")).is_err());
        assert_eq!(shell("true"), Ok(String::new()));
        assert!(shell("exit 1").is_err());
        let early = "echo 'xset:  unable to open display \":0\"' >&2; exit 1";
        assert_eq!(shell(early), Err(Error::NoDisplay));
    }

    // spec 08 R10
    #[test]
    fn xset_is_asked_where_kscreen_is_absent_or_fails() {
        let turned_by_xset = |kscreen| {
            let mut is_asked = false;
            let done = first_that_works(kscreen, || {
                is_asked = true;
                Ok(())
            });
            assert_eq!(done, Ok(()));
            is_asked
        };
        assert!(turned_by_xset(None));
        assert!(turned_by_xset(Some(Err(Error::TimedOut))));
        assert!(!turned_by_xset(Some(Ok(()))));
    }

    // spec 08 R1
    /// It hangs while the TV changes its mode, once. Another process: PATH belongs to the whole program.
    #[test]
    fn a_kscreen_that_hung_once_is_asked_at_the_next_wake() {
        const MARK: &str = "GAMECORE_TEST_KSCREEN";
        if std::env::var_os(MARK).is_some() {
            let screen = LinuxScreen::default();
            assert!(screen.turn(true).is_err());
            assert_eq!(screen.turn(true), Ok(()));
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let program = |name: &str, script: &str| {
            let path = folder.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        program("kscreen-doctor", "[ -e \"$0.hung\" ] && exit 0\n: > \"$0.hung\"\nexec sleep 20");
        program("xset", "exit 1");
        let _socket = UnixListener::bind(folder.path().join("wayland-0")).unwrap();
        let path = format!("{}:{}", folder.path().display(), std::env::var("PATH").unwrap());
        let test = "linux::screen::tests::a_kscreen_that_hung_once_is_asked_at_the_next_wake";
        let answer = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env(MARK, "1")
            .env("PATH", path)
            .env("XDG_RUNTIME_DIR", folder.path())
            .output()
            .unwrap();
        let words = String::from_utf8_lossy(&answer.stdout);
        assert!(answer.status.success() && words.contains("1 passed"), "{words}");
    }
}
