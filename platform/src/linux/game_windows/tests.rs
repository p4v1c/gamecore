//! On a real desktop, so in a virtual machine and never by themselves:
//! copy the test program there, stop GameCore, then in the session of the player run
//! `<program> --ignored --exact linux::game_windows::tests::on_a_real_desktop --nocapture`.

use std::{env, ffi::OsString};

use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask,
            PropMode, Rectangle, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

use super::*;
use crate::{
    CloseHint, EnvChange, Fullscreen, Launch, Processes, SESSION_VARIABLE,
    linux::{desktop_access, processes::LinuxProcesses},
};

const CLASS: &str = "GC_TEST_CLASS";
const GREEN: u32 = 0x00_20_C0_40;

/// Ended when the test does, whatever happened.
struct Program(Box<dyn Tree>);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.terminate();
    }
}

fn start(class: &str) -> Program {
    let set = vec![(SESSION_VARIABLE.into(), class.into()), (CLASS.into(), class.into())];
    let words = ["--ignored", "--exact", "linux::game_windows::tests::a_window"];
    let launch = Launch {
        program: env::current_exe().unwrap(),
        args: words.map(OsString::from).to_vec(),
        env: EnvChange { set, remove: Vec::new() },
        folder: None,
        log: None,
        as_user: false,
        held_script: None,
        sound_id: None,
        is_call: false,
    };
    Program(LinuxProcesses.spawn(launch).unwrap())
}

/// A small green window that closes when it is asked to.
#[test]
#[ignore = "the program that on_a_real_desktop starts"]
fn a_window() {
    let class = env::var(CLASS).unwrap();
    let (connection, number) = desktop_access::connect().unwrap();
    let screen = &connection.setup().roots[number];
    let window = connection.generate_id().unwrap();
    let events = CreateWindowAux::new().event_mask(EventMask::EXPOSURE).background_pixel(GREEN);
    connection
        .create_window(0, window, screen.root, 0, 0, 400, 300, 0, WindowClass::INPUT_OUTPUT, 0, &events)
        .unwrap();
    let text = AtomEnum::STRING;
    let names = format!("{class}\0{class}\0");
    connection
        .change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, text, names.as_bytes())
        .unwrap();
    connection
        .change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, text, class.as_bytes())
        .unwrap();
    let atom = |name: &[u8]| connection.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let (protocols, close) = (atom(b"WM_PROTOCOLS"), atom(b"WM_DELETE_WINDOW"));
    connection.change_property32(PropMode::REPLACE, window, protocols, AtomEnum::ATOM, &[close]).unwrap();
    let brush = connection.generate_id().unwrap();
    connection.create_gc(brush, window, &CreateGCAux::new().foreground(GREEN)).unwrap();
    connection.configure_window(window, &ConfigureWindowAux::new().x(100).y(100)).unwrap();
    connection.map_window(window).unwrap();
    connection.flush().unwrap();
    loop {
        match connection.wait_for_event().unwrap() {
            Event::Expose(_) => {
                let all = Rectangle { x: 0, y: 0, width: u16::MAX, height: u16::MAX };
                connection.poly_fill_rectangle(window, brush, &[all]).unwrap();
                connection.flush().unwrap();
            }
            Event::ClientMessage(message) if message.data.as_data32()[0] == close => return,
            _ => {}
        }
    }
}

fn wait_until(what: &str, mut is_true: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !is_true() {
        assert!(Instant::now() < end, "never: {what}");
        thread::sleep(Duration::from_millis(50));
    }
    println!("yes: {what}");
}

fn is_active(program: &Program) -> bool {
    let desk = Desk::open().unwrap();
    let active = desk.active().unwrap_or_default();
    desk.process_of(active).is_some_and(|pid| program.0.process_ids().contains(&pid))
}

// spec 05 R53, R77
#[test]
#[ignore = "needs a real desktop: see the top of this file"]
fn on_a_real_desktop() {
    let windows = LinuxGameWindows::default();
    let (never, any) = (Cancel::default(), &Fullscreen::default());
    let game = start("gc-test-game");
    let fullscreen = Fullscreen { classes: vec!["gc-test-game".into()], ..Fullscreen::default() };
    let how = Present { fullscreen: Some(fullscreen), first_window: Duration::from_secs(10) };
    assert!(windows.present(&*game.0, &how, &never).unwrap());
    wait_until("the game covers the screen", || windows.covers_screen(&*game.0, any) == Look::Got(true));
    wait_until("the game is in front", || is_active(&game));
    assert_eq!(windows.titles(&*game.0, any), Look::Got(vec!["gc-test-game".to_owned()]));
    wait_until("a small picture is green", || is_green(&windows.grab(&*game.0, any, 8, 8)));
    wait_until("a large picture is green", || is_green(&windows.grab(&*game.0, any, 48, 27)));

    let interface = start("gamecore");
    wait_until("the interface has a window", || windows.has_window(&*interface.0, any) == Look::Got(true));
    game.0.suspend().unwrap();
    assert!(windows.raise_interface().unwrap());
    wait_until("the interface is over the frozen game", || is_active(&interface));
    let is_full = || {
        let desk = Desk::open().unwrap();
        let mine = windows_of(&desk, &*game.0, &[]).unwrap();
        mine.into_iter().any(|window| desk.is_fullscreen(window))
    };
    wait_until("the frozen game is not full screen any more", || !is_full());

    game.0.resume().unwrap();
    assert!(windows.activate(&*game.0, any).unwrap());
    wait_until("the game is back in front", || is_active(&game));
    wait_until("and full screen", is_full);
    windows.park_pointer().unwrap();
    windows.release_grabs();
    assert!(game.0.ask_to_close(CloseHint::CloseWindow).unwrap());
    wait_until("the game has closed itself", || !game.0.is_alive().unwrap());
    assert_eq!(windows.has_window(&*game.0, any), Look::NotYet);
}

fn is_green(look: &Look<Picture>) -> bool {
    let green = |pixel: &[u8]| pixel == [0x20, 0xC0, 0x40];
    matches!(look, Look::Got(picture) if picture.rgb.chunks(3).all(green))
}
