//! Linux: Flatpak applications, the system's packages through `gamecore-helper`.

use std::{
    fs::{self, Permissions},
    io::Read,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process_group};

use super::session;
use crate::{CppRuntime, Error, PackRight, PackageSource, Packages, Result, ask};

/// Flathub as a source of this account. The server is a service: the system refuses its other installs,
/// which are for someone sitting at the screen.
const ADD_FLATHUB: [&str; 5] =
    ["remote-add", "--user", "--if-not-exists", "flathub", "https://dl.flathub.org/repo/flathub.flatpakrepo"];
const GONE: [&str; 4] = ["Nothing matches", "No such ref", "Can't find ref", "Couldn't find ref"];
const HELPER: &str = "/usr/lib/gamecore/gamecore-helper";
/// The sandbox of a big emulator is downloaded without a word.
const SILENCE_LIMIT: Duration = Duration::from_secs(1900);
const LIST_LIMIT: Duration = Duration::from_secs(10);
const SHORT_LIMIT: Duration = Duration::from_secs(120);
/// The catalogue asks about every pack in a row.
const LIST_IS_FRESH: Duration = Duration::from_secs(3);
/// For what a tool that has ended left in its pipe.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// (application, version)
type Apps = Vec<(String, String)>;

pub struct LinuxPackages {
    command: fn(&str) -> Command,
    silence_limit: Duration,
    apps: Mutex<Option<(Instant, Apps)>>,
}

impl Default for LinuxPackages {
    fn default() -> Self {
        Self { command: session::command, silence_limit: SILENCE_LIMIT, apps: Mutex::default() }
    }
}

impl LinuxPackages {
    fn apps(&self) -> Result<Apps> {
        let mut known = self.apps.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read, apps)) = &*known
            && read.elapsed() < LIST_IS_FRESH
        {
            return Ok(apps.clone());
        }
        let mut list = (self.command)("flatpak");
        let answer = ask(list.args(["list", "--app", "--columns=application,version"]), LIST_LIMIT)?;
        if !answer.is_success() {
            return Err(Error::other(answer.complaint()));
        }
        let row = |line: &str| {
            let (app, version) = line.split_once('\t').unwrap_or((line, ""));
            (app.trim().to_owned(), version.trim().to_owned())
        };
        let apps: Apps = answer.stdout.lines().map(row).filter(|(app, _)| !app.is_empty()).collect();
        *known = Some((Instant::now(), apps.clone()));
        Ok(apps)
    }

    fn forget_apps(&self) {
        *self.apps.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The one of `app_ids` that is there, with its version.
    fn installed_app(&self, app_ids: &[String]) -> Result<Option<(String, String)>> {
        let apps = self.apps()?;
        Ok(app_ids.iter().find_map(|id| apps.iter().find(|(app, _)| app == id).cloned()))
    }

    fn run(&self, program: &str, args: &[&str], line: &mut dyn FnMut(&str)) -> Result<()> {
        let done = stream((self.command)(program).args(args), self.silence_limit, line);
        self.forget_apps();
        done
    }

    /// Whether Flathub still has it. An error when nobody can tell: a lost network must not install the
    /// second choice.
    fn is_offered(&self, app: &str) -> Result<bool> {
        let answer =
            ask((self.command)("flatpak").args(["remote-info", "--user", "flathub", app]), SHORT_LIMIT)?;
        if answer.is_success() {
            return Ok(true);
        }
        let words = answer.complaint();
        if GONE.iter().any(|gone| words.contains(gone)) { Ok(false) } else { Err(Error::other(words)) }
    }

    fn offered_app(&self, app_ids: &[String]) -> Result<String> {
        if let [only] = app_ids {
            return Ok(only.clone());
        }
        for app in app_ids {
            if self.is_offered(app)? {
                return Ok(app.clone());
            }
            log::warn!("flatpak: {app} is not on Flathub any more");
        }
        Err(Error::other(format!("none of {} is on Flathub any more", app_ids.join(", "))))
    }

    fn install_flatpak(
        &self,
        app_ids: &[String],
        overrides: &[String],
        line: &mut dyn FnMut(&str),
    ) -> Result<()> {
        // The one that is there wins, also over a first choice that came back: its settings and saves are
        // under its name.
        let app = match self.installed_app(app_ids)? {
            Some((app, _)) => app,
            None => {
                self.run("flatpak", &ADD_FLATHUB, line)?;
                let app = self.offered_app(app_ids)?;
                self.run("flatpak", &["install", "--user", "-y", "--noninteractive", "flathub", &app], line)?;
                app
            }
        };
        if overrides.is_empty() {
            return Ok(());
        }
        // Without it the emulator starts, and finds no game, no pad or no screen.
        let answer = ask(
            (self.command)("flatpak").args(["override", "--user"]).args(overrides).arg(&app),
            SHORT_LIMIT,
        )?;
        if answer.is_success() {
            Ok(())
        } else {
            Err(Error::other(format!("{app}: its sandbox could not be opened: {}", answer.complaint())))
        }
    }

    fn helper(&self, verb: &str, pack: &str, line: &mut dyn FnMut(&str)) -> Result<()> {
        self.run("sudo", &["-n", HELPER, verb, pack], line)
    }
}

impl Packages for LinuxPackages {
    fn is_installed(&self, source: &PackageSource) -> Option<bool> {
        match source {
            PackageSource::Flatpak { app_ids, .. } => Some(self.installed_app(app_ids).ok()?.is_some()),
            PackageSource::Pacman { packages, .. } => {
                let answer = ask((self.command)("pacman").arg("-Q").args(packages), LIST_LIMIT).ok()?;
                if answer.is_success() {
                    return Some(true);
                }
                answer.stderr.contains("was not found").then_some(false)
            }
        }
    }

    fn version(&self, source: &PackageSource) -> Option<String> {
        let version = match source {
            PackageSource::Flatpak { app_ids, .. } => self.installed_app(app_ids).ok()??.1,
            PackageSource::Pacman { packages, .. } => {
                let answer =
                    ask((self.command)("pacman").arg("-Q").args(packages.first()), LIST_LIMIT).ok()?;
                answer.stdout.split_whitespace().nth(1)?.to_owned()
            }
        };
        (!version.is_empty()).then_some(version)
    }

    fn install(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        match source {
            PackageSource::Flatpak { app_ids, overrides } => self.install_flatpak(app_ids, overrides, line),
            PackageSource::Pacman { pack, .. } => self.helper("install-packages", pack, line),
        }
    }

    fn update(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        let PackageSource::Flatpak { app_ids, .. } = source else { return Ok(()) };
        match self.installed_app(app_ids)? {
            Some((app, _)) => self.run("flatpak", &["update", "-y", "--noninteractive", &app], line),
            None => Ok(()),
        }
    }

    fn remove(&self, source: &PackageSource, line: &mut dyn FnMut(&str)) -> Result<()> {
        match source {
            PackageSource::Flatpak { app_ids, .. } => match self.installed_app(app_ids)? {
                Some((app, _)) => {
                    self.run("flatpak", &["uninstall", "-y", "--noninteractive", &app], line)?;
                    // Flatpak keeps what we opened of its sandbox. The application is gone either way.
                    let reset = ask(
                        (self.command)("flatpak").args(["override", "--user", "--reset", &app]),
                        SHORT_LIMIT,
                    );
                    if let Err(error) = reset {
                        log::warn!("{app}: its sandbox was not reset: {error}");
                    }
                    Ok(())
                }
                None => Ok(()),
            },
            PackageSource::Pacman { pack, .. } => self.helper("remove-packages", pack, line),
        }
    }

    fn set_right(
        &self,
        pack: &str,
        right: PackRight,
        is_given: bool,
        line: &mut dyn FnMut(&str),
    ) -> Result<()> {
        let verb = match (right, is_given) {
            (PackRight::Usb, true) => "udev",
            (PackRight::Usb, false) => "remove-udev",
            (PackRight::Host, true) => "host-access",
            (PackRight::Host, false) => "remove-host-access",
        };
        self.helper(verb, pack, line)
    }

    fn cpp_runtime(&self) -> Option<CppRuntime> {
        None
    }

    fn install_cpp_runtime(&self, _installer: &Path) -> Result<bool> {
        Err(Error::Unavailable)
    }

    fn allow_running(&self, file: &Path) -> Result<()> {
        Ok(fs::set_permissions(file, Permissions::from_mode(0o755))?)
    }
}

/// Runs a tool that takes minutes and gives its lines as they come. One that says nothing for `silence` is
/// ended with everything it started. The error is its last line.
fn stream(command: &mut Command, silence: Duration, line: &mut dyn FnMut(&str)) -> Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => Error::Unavailable,
        _ => error.into(),
    })?;
    let (sender, lines) = mpsc::channel();
    split_lines(child.stdout.take(), sender.clone());
    split_lines(child.stderr.take(), sender);

    let mut last = String::new();
    let mut heard = Instant::now();
    let mut ended = None;
    loop {
        match lines.recv_timeout(LAST_WORDS) {
            Ok(text) => {
                line(&text);
                last = text;
                heard = Instant::now();
                continue;
            }
            // Something it started may keep the pipe open for ever.
            Err(_) if ended.is_some() => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(5)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        ended = child.try_wait()?;
        if ended.is_none() && heard.elapsed() > silence {
            end(child);
            return Err(Error::TimedOut);
        }
    }
    match ended {
        Some(status) if status.success() => Ok(()),
        _ if last.is_empty() => Err(Error::other(format!("ended with {ended:?}"))),
        _ => Err(Error::Other(last)),
    }
}

/// A line may end with `\r`: a progress bar.
fn split_lines(pipe: Option<impl Read + Send + 'static>, lines: mpsc::Sender<String>) {
    let Some(mut pipe) = pipe else { return };
    thread::spawn(move || {
        let mut line = Vec::new();
        let mut bytes = [0; 4096];
        while let Ok(read @ 1..) = pipe.read(&mut bytes) {
            for byte in bytes.iter().take(read) {
                if !matches!(byte, b'\n' | b'\r') {
                    line.push(*byte);
                    // No tool writes such a line; one that did must not fill the memory.
                    if line.len() < 4096 {
                        continue;
                    }
                }
                send(&mut line, &lines);
            }
        }
        send(&mut line, &lines);
    });
}

fn send(line: &mut Vec<u8>, lines: &mpsc::Sender<String>) {
    let text = String::from_utf8_lossy(line).trim_end().to_owned();
    line.clear();
    if !text.is_empty() {
        let _ = lines.send(text);
    }
}

fn end(mut child: Child) {
    if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        // Refused for what `sudo` runs: the helper has limits of its own.
        let _ = kill_process_group(group, Signal::TERM);
        thread::sleep(LAST_WORDS);
        let _ = kill_process_group(group, Signal::KILL);
    }
    thread::spawn(move || child.wait());
}

#[cfg(test)]
mod tests;
