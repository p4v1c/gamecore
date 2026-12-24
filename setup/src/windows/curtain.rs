//! Black over everything Windows draws by itself around a session, from power-on to the library and from "Power
//! off" to the end.
//!
//! A service of SYSTEM keeps one copy of this program on the secure desktop of the session that is on the screen:
//! the one where Windows shows "Please wait", the picture of the account, "Welcome" and "Restarting". That copy
//! paints black and nothing else. It covers the start and the end of a session only, never the lock screen, UAC
//! nor Ctrl+Alt+Del, and it lets go after a minute or at the first key or click: a sign-in that needs a password,
//! or an update that takes long, always shows up.

use std::{
    collections::HashMap,
    fs,
    io::Write,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;

use super::win32::{
    blank_window::{self, Look, Place},
    processes::{self, Child},
    screen,
    service_host::{self, Service},
    token,
};
use crate::update::last::now;

const LOOK: Look =
    Look { class: "GameCoreCurtain", place: Place::Over, text: None, tick: Duration::from_millis(30) };
const LETS_GO: Duration = Duration::from_secs(60);
/// Between two sign-ins there is no session on the screen for a moment.
const NO_SESSION: Duration = Duration::from_secs(30);
const TOO_SHORT: Duration = Duration::from_secs(5);
const TRIES: u32 = 100;
const SHORT_WAIT: Duration = Duration::from_millis(20);
const LOG_KEPT: u64 = 100_000;

/// Beside the program, where only administrators write.
fn say(text: &str) {
    let Ok(program) = std::env::current_exe() else { return };
    let log = program.with_file_name("curtain.log");
    if let Ok(mut file) = fs::File::options().create(true).append(true).open(log) {
        let _ = writeln!(file, "{} {text}", now());
    }
}

/// `gamecore-session curtain`: only Windows' own service manager starts it.
pub fn serve() -> Result<()> {
    if let Ok(log) = std::env::current_exe().map(|program| program.with_file_name("curtain.log"))
        && fs::metadata(&log).is_ok_and(|found| found.len() > LOG_KEPT)
    {
        let _ = fs::remove_file(&log);
    }
    service_host::run(super::steps::curtain::SERVICE, Box::new(Keeper::default()))
}

#[derive(Default)]
struct Shared {
    /// By session. `None`: a copy is about to start there.
    copies: Mutex<HashMap<u32, Option<Arc<Child>>>>,
    is_stopping: AtomicBool,
}

impl Shared {
    fn copies(&self) -> MutexGuard<'_, HashMap<u32, Option<Arc<Child>>>> {
        self.copies.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct Keeper(Arc<Shared>);

impl Service for Keeper {
    fn on_screen_taken(&mut self) {
        let shared = self.0.clone();
        thread::spawn(move || keep(&shared));
    }

    fn on_stop(&mut self) {
        self.0.is_stopping.store(true, Ordering::SeqCst);
        for copy in self.0.copies().values().flatten() {
            copy.end();
        }
    }
}

/// Windows ends every program of a session early in a shutdown, seconds before the screen goes off: the copy is
/// started again each time, until the session itself is gone.
fn keep(shared: &Shared) {
    let end = Instant::now() + NO_SESSION;
    let session = loop {
        match service_host::session_on_screen() {
            Some(session) => break session,
            None if Instant::now() > end => return,
            None => thread::sleep(SHORT_WAIT),
        }
    };
    {
        let mut copies = shared.copies();
        if copies.contains_key(&session) {
            return;
        }
        copies.insert(session, None);
    }
    let mut failed = 0;
    while failed < TRIES && !shared.is_stopping.load(Ordering::SeqCst) {
        let begun = Instant::now();
        match draw_in(session) {
            Ok(copy) => {
                let copy = Arc::new(copy);
                shared.copies().insert(session, Some(copy.clone()));
                // Asked to stop between the look above and this line.
                if shared.is_stopping.load(Ordering::SeqCst) {
                    copy.end();
                }
                copy.wait(None);
                shared.copies().insert(session, None);
            }
            Err(error) => say(&format!("no curtain in session {session}: {error:#}")),
        }
        if begun.elapsed() > TOO_SHORT {
            failed = 0;
        } else {
            failed += 1;
            thread::sleep(SHORT_WAIT);
        }
    }
    shared.copies().remove(&session);
}

fn draw_in(session: u32) -> Result<Child> {
    let token = token::own_rights_in(session)?;
    processes::start_on(&token, &std::env::current_exe()?, "curtain-draw", r"winsta0\winlogon")
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    /// Set by Windows a moment before it leaves the player's desktop to end the session.
    is_ending: bool,
    is_players_desktop: bool,
    is_touched: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Act {
    Nothing,
    /// Again at every tick: Windows puts its own screens on top as they come.
    Cover,
    Close,
    Open(&'static str),
}

struct Curtain {
    is_closed: bool,
    is_signed_in: bool,
    since: Instant,
}

impl Curtain {
    fn new(now: Instant) -> Self {
        Self { is_closed: true, is_signed_in: false, since: now }
    }

    fn tick(&mut self, now: Instant, seen: Seen) -> Act {
        if !self.is_closed && self.is_signed_in {
            if !seen.is_ending {
                return Act::Nothing;
            }
            *self = Self::new(now);
            return Act::Close;
        }
        if !seen.is_ending && seen.is_players_desktop {
            self.is_signed_in = true;
            return self.open("the player is signed in");
        }
        if !self.is_closed {
            return Act::Nothing;
        }
        if now.duration_since(self.since) > LETS_GO {
            return self.open("Windows takes long, its own screen may say why");
        }
        if seen.is_touched {
            return self.open("a key or a click");
        }
        Act::Cover
    }

    fn open(&mut self, why: &'static str) -> Act {
        if std::mem::replace(&mut self.is_closed, false) { Act::Open(why) } else { Act::Nothing }
    }
}

/// `gamecore-session curtain-draw`: the copy that paints, on the desktop of the sign-in.
pub fn draw() -> Result<()> {
    let mut curtain = Curtain::new(Instant::now());
    let mut is_first = true;
    blank_window::run(&LOOK, move |window| {
        let is_ending = screen::is_ending();
        let seen = Seen {
            is_ending,
            is_players_desktop: screen::shows_the_players_desktop(),
            is_touched: screen::is_touched(),
        };
        let act = curtain.tick(Instant::now(), seen);
        let is_first = std::mem::take(&mut is_first);
        match act {
            Act::Nothing => {}
            Act::Cover | Act::Close => {
                // The window behind too: at the end of a session Windows ends this program before that window.
                if is_ending {
                    screen::set_sign_in_alpha(0);
                }
                window.cover();
                if is_first || act == Act::Close {
                    window.paint();
                    say(if is_ending { "closed: the session ends" } else { "closed: the session starts" });
                }
            }
            Act::Open(why) => {
                screen::set_sign_in_alpha(u8::MAX);
                window.hide();
                say(&format!("open: {why}"));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGN_IN: Seen = Seen { is_ending: false, is_players_desktop: false, is_touched: false };
    const PLAYING: Seen = Seen { is_players_desktop: true, ..SIGN_IN };

    #[test]
    fn it_covers_the_start_and_the_end_of_a_session_only() {
        let start = Instant::now();
        let mut curtain = Curtain::new(start);
        assert_eq!(curtain.tick(start, SIGN_IN), Act::Cover);
        assert!(matches!(curtain.tick(start, PLAYING), Act::Open(_)));
        // The lock screen, UAC, Ctrl+Alt+Del.
        assert_eq!(curtain.tick(start, SIGN_IN), Act::Nothing);
        assert_eq!(curtain.tick(start, Seen { is_ending: true, ..PLAYING }), Act::Close);
        assert_eq!(curtain.tick(start, Seen { is_ending: true, ..SIGN_IN }), Act::Cover);
    }

    // spec 11 R64
    #[test]
    fn whoever_has_to_do_something_sees_the_screen_of_windows() {
        let start = Instant::now();
        let mut curtain = Curtain::new(start);
        assert_eq!(curtain.tick(start + LETS_GO, SIGN_IN), Act::Cover);
        assert!(matches!(curtain.tick(start + LETS_GO + SHORT_WAIT, SIGN_IN), Act::Open(_)));
        assert_eq!(curtain.tick(start + LETS_GO * 2, SIGN_IN), Act::Nothing);
        let mut curtain = Curtain::new(start);
        assert!(matches!(curtain.tick(start, Seen { is_touched: true, ..SIGN_IN }), Act::Open(_)));
        // The sign-in that follows still opens it for good, and its end closes it again.
        assert_eq!(curtain.tick(start, PLAYING), Act::Nothing);
        assert_eq!(curtain.tick(start, Seen { is_ending: true, ..PLAYING }), Act::Close);
    }
}
