//! Linux: which display the TV shows. The server is a system unit, so nobody tells it. Spec 05 §1.4, §1.11.
//!
//! All that needs the screen asks `connect()` here, so that it is found once.

mod cookie;

use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};

use rustix::process::getuid;
use x11rb::{
    connection::Connection,
    rust_connection::{DefaultStream, RustConnection},
};

use crate::{DesktopAccess, DesktopBlocker, EnvChange, Error, Result};

const SOCKETS: &str = "/tmp/.X11-unix";
/// A display that does not answer by then is not the TV's.
const ANSWER: Duration = Duration::from_secs(5);
/// The server is up before the display at every start of the PC: a failure is never kept.
const TRY_AGAIN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Display {
    /// `:0`.
    name: String,
    cookie: Option<PathBuf>,
}

impl Display {
    fn new(name: impl Into<String>, cookie: Option<PathBuf>) -> Self {
        Self { name: name.into(), cookie }
    }

    fn open(&self) -> Result<(RustConnection, usize)> {
        let name = self.name.strip_prefix(':').unwrap_or(&self.name);
        let (number, screen) = name.split_once('.').unwrap_or((name, "0"));
        let screen = screen.parse().unwrap_or(0);
        let socket = UnixStream::connect(Path::new(SOCKETS).join(format!("X{number}")))?;
        let (stream, _) = DefaultStream::from_unix_stream(socket)?;
        let cookie = self.cookie.as_deref().and_then(|file| cookie::read(file, number)).unwrap_or_default();
        let kind = if cookie.is_empty() { Vec::new() } else { cookie::KIND.to_vec() };
        let connection = RustConnection::connect_to_stream_with_auth_info(stream, screen, kind, cookie)
            .map_err(Error::other)?;
        if connection.setup().roots.len() <= screen {
            return Err(Error::other(format!("{} has no screen {screen}", self.name)));
        }
        Ok((connection, screen))
    }

    /// `open` waits for ever for a server that took the connection and says nothing.
    fn open_in_time(&self) -> Result<(RustConnection, usize)> {
        let (sender, answer) = mpsc::channel();
        let display = self.clone();
        thread::spawn(move || {
            let _ = sender.send(display.open());
        });
        answer.recv_timeout(ANSWER).map_err(|_| Error::TimedOut)?
    }
}

/// What was found, for as long as the same graphical session is there.
#[derive(Default)]
struct Found {
    /// The text of `session.env` when this was found. It holds the time the session started.
    session: Option<String>,
    probed: Option<Display>,
    try_again: Option<Instant>,
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// A connection to the TV's display, and the number of its screen.
pub fn connect() -> Result<(RustConnection, usize)> {
    find().open_in_time()
}

fn runtime_folder() -> PathBuf {
    let set = env::var_os("XDG_RUNTIME_DIR").filter(|folder| !folder.is_empty());
    set.map_or_else(|| format!("/run/user/{}", getuid().as_raw()).into(), PathBuf::from)
}

fn find() -> Display {
    let given = |name| env::var(name).ok().filter(|value| !value.is_empty());
    if let (Some(name), Some(cookie)) = (given("DISPLAY"), given("XAUTHORITY")) {
        return Display::new(name, Some(cookie.into()));
    }
    let session = fs::read_to_string(runtime_folder().join("gamecore/session.env")).ok();
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    let found = found.get_or_insert_default();
    let is_socket = |display: &Display| display.open_in_time().is_ok();
    found.look(session, given("DISPLAY"), Instant::now(), || probe(is_socket))
}

impl Found {
    fn look(
        &mut self,
        session: Option<String>,
        given: Option<String>,
        now: Instant,
        probe: impl FnOnce() -> Option<Display>,
    ) -> Display {
        // A display outlives nothing: its cookie is deleted with the session that made it.
        if self.session != session {
            *self = Self { session, ..Self::default() };
        }
        if let Some(display) = self.session.as_deref().and_then(declared) {
            return display;
        }
        if self.probed.is_none() && self.try_again.is_none_or(|at| now >= at) {
            self.probed = probe();
            self.try_again = Some(Instant::now().max(now) + TRY_AGAIN);
        }
        let first_cookie = || cookies().into_iter().next();
        self.probed.clone().unwrap_or_else(|| Display::new(given.unwrap_or(":0".into()), first_cookie()))
    }
}

/// `KEY=value` lines, written by the graphical session when it starts and removed when it ends.
fn declared(session: &str) -> Option<Display> {
    let value = |wanted: &str| {
        let mut pairs = session.lines().filter_map(|line| line.split_once('='));
        pairs
            .find(|(name, _)| name.trim() == wanted)
            .map(|(_, value)| value.trim())
            .filter(|it| !it.is_empty())
    };
    Some(Display::new(value("DISPLAY")?, value("XAUTHORITY").map(PathBuf::from)))
}

/// The first display that opens. Its number cannot be guessed: a PC may have two, and only one that answers.
fn probe(answers: impl Fn(&Display) -> bool) -> Option<Display> {
    let sockets = fs::read_dir(SOCKETS).ok()?.flatten();
    let mut numbers: Vec<u32> =
        sockets.filter_map(|entry| entry.file_name().to_str()?.strip_prefix('X')?.parse().ok()).collect();
    numbers.sort_unstable();
    let cookies: Vec<_> = cookies().into_iter().map(Some).chain([None]).collect();
    let every = numbers.iter().flat_map(|number| {
        cookies.iter().map(move |cookie| Display::new(format!(":{number}"), cookie.clone()))
    });
    let found = every.into_iter().find(answers);
    match &found {
        Some(display) => log::info!("the display {} answers", display.name),
        None => log::info!("no display answers yet"),
    }
    found
}

/// The cookie files of this account, newest first: who starts the display chooses where it goes.
fn cookies() -> Vec<PathBuf> {
    let me = getuid().as_raw();
    let runtime = PathBuf::from(format!("/run/user/{me}"));
    let mut found: Vec<(SystemTime, PathBuf)> = [Path::new("/tmp"), &runtime]
        .into_iter()
        .flat_map(|folder| fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"xauth_"))
        .filter_map(|entry| {
            let about = entry.metadata().ok().filter(|about| about.uid() == me)?;
            Some((about.modified().ok()?, entry.path()))
        })
        .collect();
    found.sort_by_key(|one| std::cmp::Reverse(one.0));
    let own =
        env::var_os("HOME").map(|home| Path::new(&home).join(".Xauthority")).filter(|file| file.exists());
    found.into_iter().map(|(_, path)| path).chain(own).collect()
}

#[derive(Default)]
pub struct LinuxDesktopAccess;

impl DesktopAccess for LinuxDesktopAccess {
    fn launch_blocker(&self) -> Option<DesktopBlocker> {
        None
    }

    fn child_env(&self) -> EnvChange {
        let display = find();
        let mut set: Vec<(OsString, OsString)> = vec![("DISPLAY".into(), display.name.into())];
        // The whole stack is X11: a toolkit that finds Wayland tries it and ends without a word.
        let mut remove = vec!["WAYLAND_DISPLAY".into()];
        match display.cookie {
            Some(cookie) => set.push(("XAUTHORITY".into(), cookie.into())),
            None => remove.push("XAUTHORITY".into()),
        }
        let runtime = runtime_folder();
        if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none_or(|value| value.is_empty()) {
            let bus = format!("unix:path={}", runtime.join("bus").display());
            set.push(("DBUS_SESSION_BUS_ADDRESS".into(), bus.into()));
        }
        set.push(("XDG_RUNTIME_DIR".into(), runtime.into()));
        EnvChange { set, remove }
    }

    fn forget(&self) {
        *FOUND.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(display: &str, started: u32) -> Option<String> {
        Some(format!("DISPLAY={display}\nXAUTHORITY=/tmp/xauth_a\nSTARTED={started}\n"))
    }

    // spec 05 R43
    #[test]
    fn a_failed_probe_is_tried_again_and_a_good_one_kept() {
        let mut found = Found::default();
        let start = Instant::now();
        let seen = Display::new(":1", None);
        assert_eq!(found.look(None, None, start, || None).name, ":0");
        assert_eq!(found.look(None, None, start, || panic!("too soon")).name, ":0");
        let later = Instant::now() + TRY_AGAIN;
        assert_eq!(found.look(None, None, later, || Some(seen.clone())), seen);
        let much_later = later + TRY_AGAIN * 9;
        assert_eq!(found.look(None, None, much_later, || panic!("it was found")), seen);
    }

    // spec 05 R43
    #[test]
    fn a_new_session_forgets_the_display_of_the_old_one() {
        let mut found = Found::default();
        let now = Instant::now();
        found.look(None, None, now, || Some(Display::new(":7", None)));
        assert_eq!(found.look(session(":1", 1), None, now, || panic!("declared")).name, ":1");
        assert_eq!(found.look(None, None, now, || Some(Display::new(":2", None))).name, ":2");
    }

    #[test]
    fn a_session_says_its_display() {
        let display = declared(&session(":1", 5).unwrap()).unwrap();
        assert_eq!(display, Display::new(":1", Some("/tmp/xauth_a".into())));
        assert_eq!(declared("DISPLAY=\nXAUTHORITY=x"), None);
        assert_eq!(declared("DISPLAY=:0\n").unwrap().cookie, None);
    }

    // spec 05 R78
    #[test]
    fn a_game_never_sees_wayland() {
        let env = LinuxDesktopAccess.child_env();
        assert!(env.remove.contains(&"WAYLAND_DISPLAY".into()));
        assert!(env.set.iter().any(|(name, _)| name == "XDG_RUNTIME_DIR"));
    }
}
