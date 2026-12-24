//! Linux: `xrandr` in GameCore's own session, which is X11. On a Wayland desktop of KDE it cannot change the
//! mode, and `kscreen-doctor` is asked.

mod read;

use std::{
    env, fs,
    os::unix::fs::FileTypeExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::{desktop_access::LinuxDesktopAccess, session};
use crate::{DesktopAccess, DisplayMode, DisplayModes, DisplayState, Error, Result, ask};

/// They answer in some milliseconds. `kscreen-doctor`, asked from a system service, was seen to never answer.
const LIMIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct LinuxDisplayModes {
    /// `kscreen-doctor` took all its time once: it will the next time too.
    does_kscreen_hang: AtomicBool,
}

impl DisplayModes for LinuxDisplayModes {
    fn state(&self) -> Result<Option<DisplayState>> {
        let mut xrandr = x_command("xrandr");
        xrandr.arg("--query");
        let kscreen = wayland_command("kscreen-doctor").map(|mut command| {
            command.arg("-o");
            command
        });
        self.read(kscreen, xrandr, LIMIT)
    }

    fn apply(&self, output: &str, mode: &DisplayMode, keep: bool) -> Result<()> {
        if keep {
            return Ok(());
        }
        let mut command = match &mode.id {
            // One size and rate can be there twice: only the id names a mode.
            Some(id) => {
                let mut command = wayland_command("kscreen-doctor").ok_or(Error::Unavailable)?;
                command.arg(format!("output.{output}.mode.{id}"));
                command
            }
            None => {
                let mut command = x_command("xrandr");
                command.args(["--output", output, "--mode", &format!("{}x{}", mode.width, mode.height)]);
                command.args(["--rate", &mode.rate.to_string()]);
                command
            }
        };
        run(&mut command, LIMIT).map(|_| ())
    }
}

impl LinuxDisplayModes {
    fn read(
        &self,
        kscreen: Option<Command>,
        mut xrandr: Command,
        limit: Duration,
    ) -> Result<Option<DisplayState>> {
        if let Some(mut kscreen) = kscreen.filter(|_| !self.does_kscreen_hang.load(Ordering::Relaxed)) {
            match run(&mut kscreen, limit) {
                Ok(answer) => {
                    if let Some(state) = read::kscreen(&answer) {
                        return Ok(Some(state));
                    }
                }
                Err(Error::Unavailable) => {}
                Err(error) => {
                    self.does_kscreen_hang.store(error == Error::TimedOut, Ordering::Relaxed);
                    log::warn!("kscreen-doctor: {error}; xrandr is asked");
                }
            }
        }
        Ok(read::xrandr(&run(&mut xrandr, limit)?))
    }
}

/// A program that talks to the X server of the TV, which the server's own unit knows nothing about.
fn x_command(program: &str) -> Command {
    let mut command = session::command(program);
    let env = LinuxDesktopAccess.child_env();
    for name in env.remove {
        command.env_remove(name);
    }
    command.envs(env.set);
    command
}

/// `None`: no Wayland session.
fn wayland_command(program: &str) -> Option<Command> {
    let given = env::var_os("XDG_RUNTIME_DIR").filter(|folder| !folder.is_empty());
    let folder = given
        .map_or_else(|| format!("/run/user/{}", rustix::process::getuid().as_raw()).into(), PathBuf::from);
    // `wayland-0` nearly everywhere, but nobody promises it.
    let socket = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_socket()))
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().starts_with("wayland-"))
        .min()?;
    let mut command = session::command(program);
    command.env("WAYLAND_DISPLAY", socket);
    Some(command)
}

fn run(command: &mut Command, limit: Duration) -> Result<String> {
    let answer = ask(command, limit)?;
    if answer.is_success() { Ok(answer.stdout) } else { Err(Error::other(answer.complaint())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    fn xrandr() -> Command {
        shell("printf 'HDMI-1 connected 1920x1080+0+0\\n   1920x1080  60.00*+\\n'")
    }

    // spec 08 R66, R89
    #[test]
    fn a_kscreen_that_hangs_leaves_the_place_to_xrandr_and_is_not_asked_again() {
        let modes = LinuxDisplayModes::default();
        let state = modes.read(Some(shell("exec sleep 30")), xrandr(), Duration::from_millis(300)).unwrap();
        assert_eq!(state.unwrap().tool, "xrandr");

        let good = "printf 'Output: 1 DP-1\\n Modes: 1:800x600@60.00*\\n'";
        let state = modes.read(Some(shell(good)), xrandr(), LIMIT).unwrap();
        assert_eq!(state.unwrap().tool, "xrandr");
        let state = LinuxDisplayModes::default().read(Some(shell(good)), xrandr(), LIMIT).unwrap();
        assert_eq!(state.unwrap().tool, "kscreen");
    }

    #[test]
    fn a_kscreen_that_fails_once_is_asked_the_next_time() {
        let modes = LinuxDisplayModes::default();
        assert_eq!(modes.read(Some(shell("exit 1")), xrandr(), LIMIT).unwrap().unwrap().tool, "xrandr");
        assert!(!modes.does_kscreen_hang.load(Ordering::Relaxed));
        assert!(modes.read(None, shell("echo no display >&2; exit 1"), LIMIT).is_err());
    }
}
