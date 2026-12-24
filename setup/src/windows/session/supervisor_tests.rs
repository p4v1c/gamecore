use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use anyhow::bail;

use super::*;

type ExitCode = Rc<Cell<Option<u32>>>;

/// A server and an interface that are not there, and a clock that is moved by hand.
#[derive(Default)]
struct Pc {
    started: RefCell<Vec<(Part, ExitCode)>>,
    refuses: Cell<bool>,
    answers: Cell<bool>,
}

struct Fake(ExitCode);

impl Program for Fake {
    fn exit_code(&self) -> Option<u32> {
        self.0.get()
    }

    fn end(&self) {
        self.0.set(Some(1));
    }

    fn pid(&self) -> u32 {
        7
    }
}

impl Pc {
    fn new() -> Self {
        let pc = Self::default();
        pc.answers.set(true);
        pc
    }

    fn supervisor(&self, now: Instant) -> Supervisor<'_> {
        let start = |part| -> Result<Box<dyn Program>> {
            if self.refuses.get() {
                bail!("no");
            }
            let code = Rc::new(Cell::new(None));
            self.started.borrow_mut().push((part, code.clone()));
            Ok(Box::new(Fake(code)))
        };
        Supervisor::new(now, Box::new(start), Box::new(|| self.answers.get()))
    }

    fn count(&self, part: Part) -> usize {
        self.started.borrow().iter().filter(|(started, _)| *started == part).count()
    }

    fn ends(&self, part: Part, code: u32) {
        let started = self.started.borrow();
        started.iter().rev().find(|(started, _)| *started == part).unwrap().1.set(Some(code));
    }
}

const SECOND: Duration = Duration::from_secs(1);

/// Ticks once a second, as the program does.
fn run(supervisor: &mut Supervisor, now: &mut Instant, seconds: u32) {
    for _ in 0..seconds {
        *now += SECOND;
        supervisor.tick(*now);
    }
}

// spec 11 R62
#[test]
fn a_crash_is_followed_by_a_start_and_many_by_a_slower_one() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    assert_eq!((pc.count(Part::Server), pc.count(Part::Interface)), (1, 1));
    // The first at once: a game may be running.
    pc.ends(Part::Server, 1);
    run(&mut supervisor, &mut now, 1);
    assert_eq!(pc.count(Part::Server), 2);
    for crash in 2..MANY {
        pc.ends(Part::Server, 1);
        run(&mut supervisor, &mut now, 5);
        assert_eq!(pc.count(Part::Server), crash, "too early");
        run(&mut supervisor, &mut now, 1);
        assert_eq!(pc.count(Part::Server), crash + 1);
    }
    pc.ends(Part::Server, 1);
    run(&mut supervisor, &mut now, 59);
    assert_eq!(pc.count(Part::Server), MANY);
    run(&mut supervisor, &mut now, 2);
    assert_eq!(pc.count(Part::Server), MANY + 1, "never given up");
    // Long after, one crash is one crash again.
    run(&mut supervisor, &mut now, 300);
    pc.ends(Part::Server, 1);
    run(&mut supervisor, &mut now, 6);
    assert_eq!(pc.count(Part::Server), MANY + 2);
    assert_eq!(pc.count(Part::Interface), 1);
}

// spec 11 R62
#[test]
fn an_interface_that_was_left_stays_closed_until_it_is_asked_for() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    pc.ends(Part::Interface, 0);
    now += SECOND;
    assert!(supervisor.tick(now));
    run(&mut supervisor, &mut now, 200);
    assert_eq!(pc.count(Part::Interface), 1);
    assert!(supervisor.is_left() && supervisor.show(now));
    assert!(!supervisor.is_left() && !supervisor.show(now));
    assert_eq!(pc.count(Part::Interface), 2);
}

// spec 11 R75
#[test]
fn an_interface_that_crashed_is_not_a_closed_one() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    // Ended by force, as an update does.
    pc.ends(Part::Interface, 1);
    run(&mut supervisor, &mut now, 1);
    assert!(!supervisor.is_left());
    run(&mut supervisor, &mut now, 5);
    assert_eq!(pc.count(Part::Interface), 2);
}

#[test]
fn a_server_that_ends_well_was_not_left() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    pc.ends(Part::Server, 0);
    run(&mut supervisor, &mut now, 6);
    assert_eq!(pc.count(Part::Server), 2);
}

#[test]
fn a_program_that_does_not_start_is_tried_again() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    pc.refuses.set(true);
    let mut supervisor = pc.supervisor(now);
    run(&mut supervisor, &mut now, 20);
    pc.refuses.set(false);
    run(&mut supervisor, &mut now, 6);
    assert_eq!((pc.count(Part::Server), pc.count(Part::Interface)), (1, 1));
}

#[test]
fn a_server_that_runs_and_answers_nothing_is_replaced() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    run(&mut supervisor, &mut now, 30);
    pc.answers.set(false);
    run(&mut supervisor, &mut now, 20);
    assert_eq!(pc.count(Part::Server), 1);
    run(&mut supervisor, &mut now, 20);
    assert_eq!(pc.count(Part::Server), 2);
    // The new one gets its time to start.
    run(&mut supervisor, &mut now, 170);
    assert_eq!(pc.count(Part::Server), 2);
}

#[test]
fn a_sleep_of_the_pc_is_no_silence_of_the_server() {
    let (pc, mut now) = (Pc::new(), Instant::now());
    let mut supervisor = pc.supervisor(now);
    run(&mut supervisor, &mut now, 30);
    pc.answers.set(false);
    run(&mut supervisor, &mut now, 20);
    now += Duration::from_secs(3600);
    supervisor.tick(now);
    run(&mut supervisor, &mut now, 12);
    pc.answers.set(true);
    run(&mut supervisor, &mut now, 30);
    assert_eq!(pc.count(Part::Server), 1);
}
