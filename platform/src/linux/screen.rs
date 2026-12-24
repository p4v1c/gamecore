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
const LIMIT: Duration = Duration::from_secs(5);
/// What a program says when it did nothing and still ends with 0: `xset dpms` on XWayland does.
const DID_NOTHING: [&str; 2] = ["does not have extension", "unknown option"];

#[derive(Default)]
pub struct LinuxScreen {
    /// `kscreen-doctor` took all its time once: it will the next time too.
    does_kscreen_hang: AtomicBool,
    are_x_timers_held: AtomicBool,
}

impl Screen for LinuxScreen {
    fn turn(&self, on: bool) -> Result<()> {
        let word = if on { "on" } else { "off" };
        let xset = || run(x_command("xset").args(["dpms", "force", word])).map(|_| ());
        first_that_works(self.turn_by_kscreen(word), xset)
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

impl LinuxScreen {
    /// `None`: this is no session of KDE on Wayland, where only its own program reaches the screen.
    fn turn_by_kscreen(&self, word: &str) -> Option<Result<()>> {
        if self.does_kscreen_hang.load(Ordering::Relaxed) {
            return None;
        }
        let answer = run(kde::wayland_command("kscreen-doctor")?.args(["--dpms", word]));
        match answer {
            Err(Error::Unavailable) => return None,
            Err(Error::TimedOut) => self.does_kscreen_hang.store(true, Ordering::Relaxed),
            _ => {}
        }
        Some(answer.map(|_| ()))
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
    let first_line = answer.complaint().lines().next().unwrap_or_default().to_owned();
    Err(Error::other(format!("{}: {first_line}", command.get_program().display())))
}

fn did_nothing(words: &str) -> bool {
    DID_NOTHING.iter().any(|refusal| words.contains(refusal))
}

#[cfg(test)]
mod tests {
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

    // spec 08 R89
    #[test]
    fn a_kscreen_that_hung_is_not_asked_again() {
        let screen = LinuxScreen::default();
        screen.does_kscreen_hang.store(true, Ordering::Relaxed);
        assert!(screen.turn_by_kscreen("on").is_none());
    }
}
