//! Keeps the server and the interface running. Nobody can start them again by hand on a console.
//!
//! Every effect is given to it, and the time too: the tests drive it with a false server and a false interface.

use std::time::{Duration, Instant};

use anyhow::Result;

const AFTER_A_CRASH: Duration = Duration::from_secs(5);
const AFTER_MANY: Duration = Duration::from_secs(60);
const MANY: usize = 5;
const WINDOW: Duration = Duration::from_secs(120);

const LOOK_EVERY: Duration = Duration::from_secs(10);
const SILENT_LOOKS: u32 = 3;
/// The first start after an update may have a database to bring up to date.
const FIRST_ANSWER: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Server,
    Interface,
}

/// A program that was started.
pub trait Program {
    /// `None`: it still runs.
    fn exit_code(&self) -> Option<u32>;
    fn end(&self);
    fn pid(&self) -> u32;
}

type Start<'a> = Box<dyn FnMut(Part) -> Result<Box<dyn Program>> + 'a>;

struct Child {
    part: Part,
    program: Option<Box<dyn Program>>,
    crashes: Vec<Instant>,
    /// Not before.
    next: Option<Instant>,
    /// The player left it on purpose.
    is_left: bool,
}

impl Child {
    fn new(part: Part) -> Self {
        Self { part, program: None, crashes: Vec::new(), next: None, is_left: false }
    }

    fn start(&mut self, now: Instant, start: &mut Start) {
        match start(self.part) {
            Ok(program) => {
                log::info!("{:?} started ({})", self.part, program.pid());
                self.program = Some(program);
            }
            Err(error) => {
                log::error!("{:?} does not start: {error:#}", self.part);
                self.next = Some(now + AFTER_A_CRASH);
            }
        }
    }

    /// Whether the player has just left it.
    fn look(&mut self, now: Instant, start: &mut Start) -> bool {
        let Some(program) = &self.program else {
            if !self.is_left && self.next.is_none_or(|next| now >= next) {
                self.start(now, start);
            }
            return false;
        };
        let Some(code) = program.exit_code() else { return false };
        self.program = None;
        // The interface ends with 0 when the player chose to leave, and only then. The server never does.
        if code == 0 && self.part == Part::Interface {
            log::info!("the interface was left");
            self.is_left = true;
            return true;
        }
        self.crashes.retain(|crash| now.duration_since(*crash) < WINDOW);
        self.crashes.push(now);
        let delay = match self.crashes.len() {
            // Under a game that goes on: the player should not notice.
            1 => Duration::ZERO,
            MANY.. => AFTER_MANY,
            _ => AFTER_A_CRASH,
        };
        self.next = Some(now + delay);
        log::warn!("{:?} ended with {code:#x}; it starts again in {} s", self.part, delay.as_secs());
        if delay.is_zero() {
            self.start(now, start);
        }
        false
    }
}

/// Asks the server whether it is there. A server that runs and answers nothing shows a dead console.
struct Pulse {
    last: Instant,
    begun: Instant,
    has_answered: bool,
    silent: u32,
}

impl Pulse {
    fn new(now: Instant) -> Self {
        Self { last: now, begun: now, has_answered: false, silent: 0 }
    }

    /// Whether it has been silent for too long.
    fn is_lost(&mut self, now: Instant, is_ready: &mut dyn FnMut() -> bool) -> bool {
        let since = now.duration_since(self.last);
        if since < LOOK_EVERY {
            return false;
        }
        self.last = now;
        // The PC slept: what was counted before says nothing about now.
        if since > LOOK_EVERY * 2 {
            self.silent = 0;
        }
        if is_ready() {
            (self.has_answered, self.silent) = (true, 0);
            return false;
        }
        if !self.has_answered && now.duration_since(self.begun) < FIRST_ANSWER {
            return false;
        }
        self.silent += 1;
        self.silent >= SILENT_LOOKS
    }
}

pub struct Supervisor<'a> {
    start: Start<'a>,
    is_ready: Box<dyn FnMut() -> bool + 'a>,
    server: Child,
    interface: Child,
    pulse: Pulse,
}

impl<'a> Supervisor<'a> {
    /// The server first; the interface right after, since it waits for the server by itself.
    pub fn new(now: Instant, start: Start<'a>, is_ready: Box<dyn FnMut() -> bool + 'a>) -> Self {
        let mut supervisor = Self {
            start,
            is_ready,
            server: Child::new(Part::Server),
            interface: Child::new(Part::Interface),
            pulse: Pulse::new(now),
        };
        supervisor.tick(now);
        supervisor
    }

    /// Whether the player has just left the interface.
    pub fn tick(&mut self, now: Instant) -> bool {
        let ran = self.server.program.is_some();
        self.server.look(now, &mut self.start);
        match &self.server.program {
            Some(server) if ran => {
                if self.pulse.is_lost(now, &mut self.is_ready) {
                    log::error!("the server runs and does not answer: it is ended");
                    server.end();
                    self.pulse = Pulse::new(now);
                }
            }
            _ => self.pulse = Pulse::new(now),
        }
        self.interface.look(now, &mut self.start)
    }

    /// The player asks for the interface. `false`: it runs already.
    pub fn show(&mut self, now: Instant) -> bool {
        if self.interface.program.as_ref().is_some_and(|program| program.exit_code().is_none()) {
            return false;
        }
        self.interface.is_left = false;
        self.interface.start(now, &mut self.start);
        true
    }

    pub fn is_left(&self) -> bool {
        self.interface.is_left
    }

    pub fn server_pid(&self) -> Option<u32> {
        self.server.program.as_ref().map(|server| server.pid())
    }
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
