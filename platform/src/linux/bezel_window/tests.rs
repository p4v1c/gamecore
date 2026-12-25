//! The watch without a screen, and once on a real display:
//! copy the test program to a virtual machine and run it there, in the session of the player, with
//! `--ignored --exact linux::bezel_window::tests::on_a_real_display --nocapture`.

use std::{
    cell::{Cell, RefCell},
    env,
    process::{Child, Command},
    sync::mpsc,
    thread,
    time::Instant,
};

use x11rb::{
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, WindowClass,
    },
    wrapper::ConnectionExt as _,
};

use super::*;
use crate::linux::desktop_access;

const SCREEN: Rect = Rect { x: 0, y: 0, w: 3840, h: 2160 };
const ELSEWHERE: Rect = Rect { x: 50, y: 60, w: 800, h: 600 };

/// One game whose windows and focus follow the time that was waited.
struct InventedDesk {
    /// How many windows there are after this many milliseconds.
    windows: Box<dyn Fn(u64) -> usize>,
    is_active: fn(u64) -> bool,
    now: Cell<u64>,
    place: Cell<Rect>,
    asked: RefCell<Vec<String>>,
}

impl InventedDesk {
    fn new(windows: impl Fn(u64) -> usize + 'static) -> Self {
        let place = Cell::new(ELSEWHERE);
        Self {
            windows: Box::new(windows),
            is_active: |_| true,
            now: Cell::default(),
            place,
            asked: RefCell::default(),
        }
    }

    fn note(&self, what: impl Into<String>) {
        self.asked.borrow_mut().push(what.into());
    }
}

impl Desk for InventedDesk {
    fn windows_of(&self, _classes: &[String]) -> Result<Vec<u32>> {
        Ok((1_u32..).take((self.windows)(self.now.get())).collect())
    }

    fn classes_shown(&self) -> Vec<String> {
        vec!["another".to_owned()]
    }

    fn is_active(&self, _classes: &[String]) -> Result<bool> {
        Ok((self.is_active)(self.now.get()))
    }

    fn place(&self, window: u32) -> Result<Option<Rect>> {
        Ok(((self.windows)(self.now.get()) >= window as usize).then_some(self.place.get()))
    }

    fn screen(&self) -> Result<Rect> {
        Ok(SCREEN)
    }

    fn put(&self, window: u32, at: Rect) -> Result<()> {
        self.note(format!("put {window} at {},{} {}x{}", at.x, at.y, at.w, at.h));
        self.place.set(at);
        Ok(())
    }

    fn ask_fullscreen(&self, window: u32) -> Result<()> {
        self.note(format!("full screen {window}"));
        self.place.set(SCREEN);
        Ok(())
    }

    fn uncover(&self, _window: u32) -> Result<()> {
        self.note("uncover");
        Ok(())
    }

    fn picture(&self, _window: u32) -> Result<Picture> {
        self.note(format!("picture at {}", self.now.get()));
        Ok(Picture { width: 1, height: 1, rgb: vec![0; 3] })
    }

    fn wait(&self, time: Duration) {
        self.now.set(self.now.get() + time.as_millis() as u64);
    }
}

fn watch() -> BezelWatch {
    BezelWatch {
        classes: vec!["game".to_owned()],
        window: None,
        is_console: true,
        timeout: Duration::from_secs(30),
        samples_at: Vec::new(),
    }
}

fn run(desk: &InventedDesk, watch: &BezelWatch) -> (BezelEnd, Vec<BezelEvent>) {
    let mut events = Vec::new();
    let end = follow(desk, watch, &Cancel::default(), &mut |event| events.push(event)).unwrap();
    (end, events)
}

#[test]
fn the_window_is_waited_for_made_full_screen_and_followed_to_its_end() {
    let desk = InventedDesk::new(|now| usize::from((5000..9000).contains(&now)));
    assert_eq!(run(&desk, &watch()), (BezelEnd::WindowGone, vec![BezelEvent::Ready]));
    assert_eq!(*desk.asked.borrow(), ["full screen 1"]);
}

#[test]
fn a_console_brings_back_a_window_that_left_the_full_screen() {
    let desk = InventedDesk::new(|now| usize::from(now < 5000));
    let end = follow(&desk, &watch(), &Cancel::default(), &mut |_| desk.place.set(ELSEWHERE));
    assert_eq!(end.unwrap(), BezelEnd::WindowGone);
    assert_eq!(*desk.asked.borrow(), ["full screen 1"; 2]);
}

#[test]
fn a_window_that_moves_is_put_back() {
    let desk = InventedDesk::new(|now| usize::from(now < 3000));
    let at = Rect { x: 10, y: 20, w: 640, h: 480 };
    let end = follow(&desk, &BezelWatch { window: Some(at), ..watch() }, &Cancel::default(), &mut |_| {
        desk.place.set(ELSEWHERE);
    });
    assert_eq!(end.unwrap(), BezelEnd::WindowGone);
    assert_eq!(*desk.asked.borrow(), ["put 1 at 10,20 640x480"; 2]);
}

#[test]
fn a_game_that_never_shows_a_window_is_given_up() {
    let desk = InventedDesk::new(|_| 0);
    assert_eq!(run(&desk, &watch()), (BezelEnd::TimedOut, vec![]));
    assert_eq!(desk.now.get(), 30_000);
}

#[test]
fn nobody_waits_any_more_once_cancelled() {
    let cancel = Cancel::default();
    cancel.cancel();
    let desk = InventedDesk::new(|_| 0);
    assert_eq!(follow(&desk, &watch(), &cancel, &mut |_| {}).unwrap(), BezelEnd::Cancelled);

    let (desk, cancel) = (InventedDesk::new(|_| 1), Cancel::default());
    let end = follow(&desk, &watch(), &cancel, &mut |_| cancel.cancel());
    assert_eq!(end.unwrap(), BezelEnd::Cancelled);
}

#[test]
fn a_start_screen_that_closes_at_once_never_gets_a_bezel() {
    let desk = InventedDesk::new(|now| usize::from(now < 300));
    assert_eq!(run(&desk, &watch()), (BezelEnd::WindowGone, vec![]));
    assert!(desk.asked.borrow().is_empty());
}

// spec 05 R72
#[test]
fn a_game_with_several_windows_is_never_moved() {
    let desk = InventedDesk::new(|_| 2);
    assert_eq!(run(&desk, &watch()), (BezelEnd::SeveralWindows, vec![]));
    assert!(desk.asked.borrow().is_empty());
}

// spec 05 R72: RetroArch opens a second window for 150 to 450 ms at its start, and the bezel was lost for good.
#[test]
fn a_second_window_that_only_passes_takes_no_bezel_away() {
    for opens in (0..4000).step_by(50) {
        let is_open = move |now| (opens..opens + 450).contains(&now);
        let desk = InventedDesk::new(move |now| if now < 8000 { 1 + usize::from(is_open(now)) } else { 0 });
        assert_eq!(run(&desk, &watch()), (BezelEnd::WindowGone, vec![BezelEvent::Ready]), "at {opens}");
    }
}

// spec 05 R72
#[test]
fn the_bezel_steps_aside_when_the_game_opens_another_window() {
    let desk = InventedDesk::new(|now| if now < 4000 { 1 } else { 2 });
    assert_eq!(run(&desk, &watch()), (BezelEnd::SeveralWindows, vec![BezelEvent::Ready]));
    assert!(desk.now.get() < 6000 + 200);
}

fn on_a_desktop(is_active: fn(u64) -> bool, is_console: bool) -> (Vec<BezelEvent>, Vec<String>) {
    let desk = InventedDesk { is_active, ..InventedDesk::new(|now| usize::from(now < 8000)) };
    let (end, events) = run(&desk, &BezelWatch { is_console, ..watch() });
    assert_eq!(end, BezelEnd::WindowGone);
    (events, desk.asked.take())
}

// spec 05 R73
#[test]
fn on_a_desktop_the_bezel_leaves_with_the_game_and_comes_back() {
    let (events, asked) = on_a_desktop(|now| !(3000..5000).contains(&now), false);
    assert_eq!(events, [BezelEvent::Ready, BezelEvent::Focus(false), BezelEvent::Focus(true)]);
    assert_eq!(asked, ["full screen 1"], "the player's window is never moved");
}

// spec 05 R73
#[test]
fn focus_that_passes_does_not_blink_the_bezel() {
    assert_eq!(on_a_desktop(|now| !(3000..3200).contains(&now), false).0, [BezelEvent::Ready]);
}

// spec 05 R73
#[test]
fn a_console_never_looks_at_the_active_window() {
    assert_eq!(on_a_desktop(|_| false, true).0, [BezelEvent::Ready]);
}

#[test]
fn pictures_are_taken_at_their_time_and_only_when_asked() {
    let desk = InventedDesk::new(|now| usize::from(now < 8000));
    let samples_at = vec![Duration::from_secs(1), Duration::from_millis(3500)];
    let (_, events) = run(&desk, &BezelWatch { samples_at, ..watch() });
    assert_eq!(events.len(), 3);
    // Ready at 700.
    assert_eq!(desk.asked.borrow()[1..], ["uncover", "picture at 1700", "picture at 4200"]);
}

const CLASS: &str = "GC_TEST_CLASS";
const GAME: &str = "gc-test-bezel-game";
const COVER: &str = "gc-test-bezel-cover";

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(class: &str) -> Program {
    let words = ["--ignored", "--exact", "linux::bezel_window::tests::a_window"];
    Program(Command::new(env::current_exe().unwrap()).args(words).env(CLASS, class).spawn().unwrap())
}

/// Black, with a green picture in the middle of it: the game. Or red and in front of all: the bezel.
#[test]
#[ignore = "the program that on_a_real_display starts"]
fn a_window() {
    let class = env::var(CLASS).unwrap();
    let is_cover = class == COVER;
    let (connection, number) = desktop_access::connect().unwrap();
    let screen = &connection.setup().roots[number];
    let window = connection.generate_id().unwrap();
    let ground = if is_cover { 0x00_FF_00_00 } else { 0 };
    let events = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY;
    let look = CreateWindowAux::new().background_pixel(ground).event_mask(events);
    let look = look.override_redirect(u32::from(is_cover));
    let (w, h) = if is_cover { (screen.width_in_pixels, screen.height_in_pixels) } else { (400, 300) };
    connection
        .create_window(0, window, screen.root, 100, 100, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &look)
        .unwrap();
    let names = format!("{class}\0{class}\0");
    let text = AtomEnum::STRING;
    connection
        .change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, text, names.as_bytes())
        .unwrap();
    let inner = connection.generate_id().unwrap();
    if is_cover {
        connection.configure_window(window, &ConfigureWindowAux::new().x(0).y(0)).unwrap();
    } else {
        let green = CreateWindowAux::new().background_pixel(0x00_20_C0_40);
        let kind = WindowClass::INPUT_OUTPUT;
        connection.create_window(0, inner, window, 0, 0, 10, 10, 0, kind, 0, &green).unwrap();
        connection.map_window(inner).unwrap();
    }
    connection.map_window(window).unwrap();
    connection.flush().unwrap();
    loop {
        connection.wait_for_event().unwrap();
        if !is_cover {
            // 4:3 in the middle, as an emulator draws an old console.
            let size = connection.get_geometry(window).unwrap().reply().unwrap();
            let (h, w) = (u32::from(size.height), u32::from(size.height) * 4 / 3);
            let left = i32::from(size.width) / 2 - w as i32 / 2;
            let middle = ConfigureWindowAux::new().x(left).y(0).width(w).height(h);
            connection.configure_window(inner, &middle).unwrap();
            connection.flush().unwrap();
        }
    }
}

fn next(events: &mpsc::Receiver<BezelEvent>, what: &str) -> BezelEvent {
    let event = events.recv_timeout(Duration::from_secs(15)).unwrap_or_else(|_| panic!("never: {what}"));
    println!("yes: {what}");
    event
}

/// Runs a watch beside the test.
fn begin(watch: BezelWatch) -> (thread::JoinHandle<Result<BezelEnd>>, mpsc::Receiver<BezelEvent>, Cancel) {
    let (sender, events) = mpsc::channel();
    let cancel = Cancel::default();
    let of_watch = cancel.clone();
    let thread = thread::spawn(move || {
        LinuxBezelWindow.watch(&watch, &of_watch, &mut |event| {
            let _ = sender.send(event);
        })
    });
    (thread, events, cancel)
}

fn wait_until(what: &str, mut is_true: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !is_true() {
        assert!(Instant::now() < end, "never: {what}");
        thread::sleep(Duration::from_millis(50));
    }
    println!("yes: {what}");
}

/// The first and the last column that are not black, in the middle line.
fn drawn(picture: &Picture) -> (usize, usize) {
    let width = picture.width as usize;
    let line = &picture.rgb[picture.height as usize / 2 * width * 3..][..width * 3];
    let lit = |pixel: &[u8]| pixel == [0x20, 0xC0, 0x40];
    let columns: Vec<_> = line.chunks(3).enumerate().filter(|(_, pixel)| lit(pixel)).collect();
    (columns.first().unwrap().0, columns.last().unwrap().0)
}

// spec 05 R72
#[test]
#[ignore = "needs a real display: see the top of this file"]
fn on_a_real_display() {
    let classes = vec!["GC-TEST-BEZEL-G*".to_owned()];
    let desk = X11Desk::open().unwrap();
    let screen = desk.screen().unwrap();
    let samples_at = vec![Duration::from_secs(1)];

    // A console: the window is full screen, read under the bezel, and brought back when it leaves.
    let game = start(GAME);
    let cover = start(COVER);
    let console = BezelWatch { classes: classes.clone(), samples_at, ..watch() };
    let (thread, events, _) = begin(console.clone());
    assert_eq!(next(&events, "the window was found"), BezelEvent::Ready);
    let window = desk.windows_of(&classes).unwrap()[0];
    let is_whole = || desk.place(window).unwrap() == Some(screen);
    wait_until("the game has the whole screen", is_whole);
    let BezelEvent::Sample(picture) = next(&events, "it was read under the bezel") else { panic!() };
    assert_eq!((picture.width, picture.height), (screen.w, screen.h));
    let (left, right) = drawn(&picture);
    let margin = (screen.w - screen.h * 4 / 3) as usize / 2;
    assert!(
        left.abs_diff(margin) <= 2 && (screen.w as usize - 1 - right).abs_diff(margin) <= 2,
        "{left} {right}"
    );
    drop(cover);
    desk.put(window, ELSEWHERE).unwrap();
    wait_until("it left the full screen", || !is_whole());
    wait_until("it is full screen again", is_whole);

    // A second window of the game: the bezel leaves.
    let second = start(GAME);
    assert_eq!(thread.join().unwrap().unwrap(), BezelEnd::SeveralWindows);
    println!("yes: it left when a second window came");
    drop(second);
    wait_until("one window is left", || desk.windows_of(&classes).unwrap().len() == 1);

    // A suspended game of the same emulator does not count.
    let frozen = start(GAME);
    wait_until("two windows", || desk.windows_of(&classes).unwrap().len() == 2);
    let freeze = |signal: &str| {
        assert!(Command::new("kill").args([signal, &frozen.0.id().to_string()]).status().unwrap().success());
    };
    freeze("-STOP");
    wait_until("the frozen one does not count", || desk.windows_of(&classes).unwrap() == [window]);
    freeze("-CONT");
    drop(frozen);
    wait_until("one window is left again", || desk.windows_of(&classes).unwrap().len() == 1);

    // A place of the player's own.
    let own = BezelWatch { window: Some(ELSEWHERE), samples_at: Vec::new(), ..console.clone() };
    let (thread, events, cancel) = begin(own);
    assert_eq!(next(&events, "the window was found again"), BezelEvent::Ready);
    wait_until("it is where the player wants it, without decorations", || {
        desk.place(window).unwrap() == Some(ELSEWHERE)
    });
    cancel.cancel();
    assert_eq!(thread.join().unwrap().unwrap(), BezelEnd::Cancelled);

    // An application: full screen, the focus is followed, and nothing is moved.
    let (thread, events, _) = begin(BezelWatch { is_console: false, samples_at: Vec::new(), ..console });
    assert_eq!(next(&events, "the window was found on a desktop"), BezelEvent::Ready);
    wait_until("the game has the whole screen again", is_whole);
    // It may not have had the focus at first.
    while events.recv_timeout(Duration::from_secs(1)).is_ok() {}
    let other = start("gc-test-another");
    assert_eq!(next(&events, "another window is active"), BezelEvent::Focus(false));
    drop(other);
    drop(game);
    assert_eq!(thread.join().unwrap().unwrap(), BezelEnd::WindowGone);
    println!("yes: it ended with the game");
}
