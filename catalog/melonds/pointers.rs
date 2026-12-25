//! The stylus of each player: an arrow on his touch screen, and a finger of his own under it.
//!
//! The right stick moves it, R2 or the stick pressed touches: the DS has none of these. With several players
//! a second mouse does the same: mice are only watched until then, for one alone is the pointer of the PC.
//!
//! Only while melonDS is in front: GameCore puts another window there before it suspends a game, and a frozen
//! program must hold no mouse.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc::Receiver,
    thread,
    time::{Duration, Instant},
};

use platform::{DeviceId, Machine, MouseEvent, PadAxis, PadButton, PadEvent, Place, Result, StylusDesk};

use super::{Job, pad_name, session::place_of};

const FRAME: Duration = Duration::from_micros(16_667);
const IDLE: Duration = Duration::from_millis(50);
/// Whether melonDS is in front.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// A worn stick clicks more than once.
const BOUNCES: Duration = Duration::from_millis(350);
/// An arrow nobody moves leaves the picture.
const HIDES: Duration = Duration::from_secs(5);
/// Of 32767: a stick at rest is seldom at zero.
const DEAD_ZONE: f64 = 0.2;
/// Widths of the touch screen in a second, for a stick pushed to its end.
const SPEED: f64 = 1.1;
/// A trigger is down past the first, and up again under the second.
const TRIGGER: (i16, i16) = (16_000, 9_000);
/// Counts of a mouse, or a click, before it is taken for used: a bump of the table stays under, and the
/// pointer in a keyboard never moves.
const IS_USED: u32 = 40;

pub struct Table<'a> {
    machine: &'a Machine,
    players: Vec<Player>,
    /// By the device in this process.
    pads: BTreeMap<DeviceId, usize>,
    names: &'a [String],
    mice: Mice,
    events: Option<Receiver<(DeviceId, PadEvent)>>,
    desk: Option<Box<dyn StylusDesk>>,
    /// Whether the touch screen is on the TV.
    pub has_touch: bool,
    is_in_front: bool,
    l3: Option<Instant>,
}

struct Player {
    /// The picture of his touch screen.
    screen: Place,
    at: (f64, f64),
    stick: (i16, i16),
    /// By R2, by the stick, by a mouse.
    presses: [bool; 3],
    is_down: bool,
    is_shown: bool,
    /// Until one fails.
    has_arrow: bool,
    used: Option<Instant>,
}

/// Which mouse is whose, in the order they are first used.
#[derive(Default)]
struct Mice {
    owners: BTreeMap<u64, usize>,
    moved: BTreeMap<u64, u32>,
    /// Since a second one was used, and until the end of the game.
    are_shared_out: bool,
}

impl<'a> Table<'a> {
    pub fn new(machine: &'a Machine, job: &'a Job, players: usize) -> Result<Self> {
        let screen = machine.window_driver.screen()?;
        let of = |player| Player::on(picture(place_of(player, players, 2, screen), players));
        // Without them the game is played all the same.
        let desk = machine.stylus.open(screen).inspect_err(|error| eprintln!("melonds: no stylus: {error}"));
        let events = machine.pad_reader.start(machine.pad_facts.clone());
        let events = events.inspect_err(|error| eprintln!("melonds: the pads are not read: {error}")).ok();
        if let Some(file) = &job.mappings {
            let _ = machine.pad_reader.load_mappings(Path::new(file));
        }
        Ok(Self {
            machine,
            players: (1..=players).map(of).collect(),
            pads: BTreeMap::new(),
            names: &job.players,
            mice: Mice::default(),
            events,
            desk: desk.ok(),
            has_touch: true,
            is_in_front: true,
            l3: None,
        })
    }

    /// Until the game ends. `switch`: L3 was pressed; it says whether the touch screen shows now.
    pub fn run(
        &mut self,
        is_alive: &mut dyn FnMut() -> bool,
        front: &dyn Fn(u64) -> bool,
        switch: &mut dyn FnMut() -> bool,
    ) {
        let (mut looked, mut last) = (Instant::now(), Instant::now());
        while is_alive() {
            let is_busy = self.players.iter().any(Player::is_busy);
            for event in self.wait(if is_busy { FRAME } else { IDLE }) {
                self.on_mouse(event);
            }
            if looked.elapsed() >= LOOK_EVERY {
                looked = Instant::now();
                // Nothing is in front for a moment, when a touch goes from one window to another.
                if let Ok(Some(window)) = self.machine.window_driver.in_front() {
                    self.come_to_front(front(window));
                }
            }
            let events: Vec<_> = self.events.iter().flat_map(Receiver::try_iter).collect();
            for (device, event) in events {
                if self.on_pad(&device, event) {
                    self.has_touch = switch();
                }
            }
            // The time a menu took is no time the stick was pushed.
            let passed = last.elapsed().min(IDLE);
            last = Instant::now();
            self.draw(passed);
        }
    }

    fn wait(&mut self, limit: Duration) -> Vec<MouseEvent> {
        let read = self.desk.as_mut().and_then(|desk| desk.mice(limit).ok());
        read.unwrap_or_else(|| {
            thread::sleep(limit);
            Vec::new()
        })
    }

    fn come_to_front(&mut self, is_in_front: bool) {
        if is_in_front == self.is_in_front {
            return;
        }
        self.is_in_front = is_in_front;
        if self.mice.are_shared_out {
            self.hold_mice(is_in_front);
        }
        if !is_in_front {
            for player in &mut self.players {
                player.presses = [false; 3];
            }
        }
    }

    fn hold_mice(&mut self, is_held: bool) {
        if let Some(Err(error)) = self.desk.as_mut().map(|desk| desk.hold_mice(is_held)) {
            eprintln!("melonds: the mice are not shared out: {error}");
        }
        if is_held {
            let _ = self.machine.game_windows.park_pointer();
        }
    }

    /// Whether it asks for the other screens.
    fn on_pad(&mut self, device: &DeviceId, event: PadEvent) -> bool {
        match event {
            PadEvent::Added => {
                let pads = self.machine.pad_reader.pads();
                let name = pads.iter().find(|pad| pad.device == *device).map(pad_name);
                let player = self.names.iter().position(|known| Some(known) == name.as_ref());
                if let Some(player) = player.filter(|player| *player < self.players.len()) {
                    self.pads.insert(device.clone(), player);
                }
                return false;
            }
            PadEvent::Button { button: PadButton::L3, is_down: true } => {
                let is_again = self.l3.is_some_and(|last| last.elapsed() < BOUNCES);
                if self.players.len() == 1 && self.is_in_front && !is_again {
                    self.l3 = Some(Instant::now());
                    return true;
                }
                return false;
            }
            _ => {}
        }
        let is_in_front = self.is_in_front;
        let Some(player) = self.pads.get(device).and_then(|player| self.players.get_mut(*player)) else {
            return false;
        };
        let [trigger, click, _] = &mut player.presses;
        match event {
            PadEvent::Axis { axis: PadAxis::RightX, value } => player.stick.0 = value,
            PadEvent::Axis { axis: PadAxis::RightY, value } => player.stick.1 = value,
            PadEvent::Axis { axis: PadAxis::R2, value } => {
                *trigger = is_in_front && value > if *trigger { TRIGGER.1 } else { TRIGGER.0 };
            }
            PadEvent::Button { button: PadButton::R3, is_down } => *click = is_in_front && is_down,
            PadEvent::Gone => {
                (player.stick, player.presses) = ((0, 0), [false; 3]);
                self.pads.remove(device);
            }
            _ => {}
        }
        false
    }

    fn on_mouse(&mut self, event: MouseEvent) {
        if self.players.len() < 2 {
            return;
        }
        if event.is_unplugged {
            if let Some(player) = self.mice.forget(event.mouse).and_then(|at| self.players.get_mut(at)) {
                player.release_mouse();
            }
            return;
        }
        if !self.is_in_front {
            return;
        }
        let Some(owner) = self.mice.owners.get(&event.mouse) else {
            if self.mice.note(event, self.players.len()) && self.mice.owners.len() > 1 {
                self.mice.are_shared_out = true;
                self.hold_mice(true);
                for player in self.mice.owners.values() {
                    if let Some(player) = self.players.get_mut(*player) {
                        player.used = Some(Instant::now());
                    }
                }
            }
            return;
        };
        let Some(player) = self.players.get_mut(*owner).filter(|_| self.mice.are_shared_out) else { return };
        player.move_by(event.dx.into(), event.dy.into());
        if let Some(is_down) = event.left {
            let [_, _, mouse] = &mut player.presses;
            *mouse = is_down;
            player.used = Some(Instant::now());
            // At once: a click may be over before the next picture.
            let has_touch = self.has_touch;
            if let Some(desk) = &mut self.desk {
                touch(desk.as_mut(), *owner, player, has_touch);
            }
        }
    }

    fn draw(&mut self, passed: Duration) {
        let is_there = self.is_in_front && self.has_touch;
        let Some(desk) = &mut self.desk else { return };
        for (at, player) in self.players.iter_mut().enumerate() {
            if is_there {
                player.follow_stick(passed);
            }
            touch(desk.as_mut(), at, player, is_there);
            let is_shown =
                is_there && player.used.is_some_and(|used| player.is_down || used.elapsed() < HIDES);
            if player.has_arrow && (is_shown || player.is_shown) {
                let place = is_shown.then(|| player.place());
                match desk.arrow(at + 1, place) {
                    Ok(()) => player.is_shown = is_shown,
                    // It would fail at every picture.
                    Err(error) => {
                        eprintln!("melonds: no arrow for player {}: {error}", at + 1);
                        player.has_arrow = false;
                    }
                }
            }
        }
    }
}

/// Down, moved, held still or lifted, as what presses says.
fn touch(desk: &mut dyn StylusDesk, at: usize, player: &mut Player, is_there: bool) {
    let is_pressed = is_there && player.presses.contains(&true);
    if is_pressed || player.is_down {
        // The end of the stroke, before the finger goes up.
        let done = desk.touch(at + 1, Some(player.place()));
        let done = if is_pressed { done } else { desk.touch(at + 1, None) };
        if let Err(error) = done
            && is_pressed != player.is_down
        {
            eprintln!("melonds: the touch of player {}: {error}", at + 1);
        }
    }
    player.is_down = is_pressed;
}

impl Player {
    fn on(screen: Place) -> Self {
        let middle = |from: i32, to: i32| f64::from(from + to) / 2.0;
        Self {
            screen,
            at: (middle(screen.left, screen.right), middle(screen.top, screen.bottom)),
            stick: (0, 0),
            presses: [false; 3],
            is_down: false,
            is_shown: false,
            has_arrow: true,
            used: None,
        }
    }

    fn place(&self) -> (i32, i32) {
        (self.at.0 as i32, self.at.1 as i32)
    }

    fn is_busy(&self) -> bool {
        self.is_down || self.presses.contains(&true) || self.stick_push().is_some()
    }

    fn release_mouse(&mut self) {
        let [_, _, mouse] = &mut self.presses;
        *mouse = false;
    }

    fn move_by(&mut self, dx: f64, dy: f64) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let inside = |at: f64, from: i32, to: i32| at.min(f64::from(to - 1)).max(from.into());
        self.at.0 = inside(self.at.0 + dx, self.screen.left, self.screen.right);
        self.at.1 = inside(self.at.1 + dy, self.screen.top, self.screen.bottom);
        self.used = Some(Instant::now());
    }

    /// The way it is pushed and how far, from 0 to 1. `None`: at rest.
    fn stick_push(&self) -> Option<(f64, f64, f64)> {
        let part = |value: i16| f64::from(value) / f64::from(i16::MAX);
        let (x, y) = (part(self.stick.0), part(self.stick.1));
        let far = x.hypot(y);
        (far > DEAD_ZONE).then(|| (x / far, y / far, ((far - DEAD_ZONE) / (1.0 - DEAD_ZONE)).min(1.0)))
    }

    fn follow_stick(&mut self, passed: Duration) {
        if let Some((x, y, far)) = self.stick_push() {
            let width = f64::from(self.screen.right - self.screen.left);
            // Squared: slow near the middle, to draw and to aim.
            let step = far * far * SPEED * width * passed.as_secs_f64();
            self.move_by(x * step, y * step);
        }
        if self.presses.contains(&true) {
            self.used = Some(Instant::now());
        }
    }
}

impl Mice {
    /// Counts what an unknown mouse does. Whether it has got a player now.
    fn note(&mut self, event: MouseEvent, players: usize) -> bool {
        let moved = self.moved.entry(event.mouse).or_default();
        let click = if event.left == Some(true) { IS_USED } else { 0 };
        *moved = moved.saturating_add(event.dx.unsigned_abs() + event.dy.unsigned_abs() + click);
        let is_used = *moved >= IS_USED;
        let free = (0..players).find(|player| !self.owners.values().any(|owner| owner == player));
        match free.filter(|_| is_used) {
            Some(player) => {
                self.owners.insert(event.mouse, player);
                true
            }
            None => false,
        }
    }

    /// Its player waits for the next mouse that is used.
    fn forget(&mut self, mouse: u64) -> Option<usize> {
        self.moved.remove(&mouse);
        self.owners.remove(&mouse)
    }
}

/// The DS screen in this half of a column: 4:3 in the middle. With three players or more it is stretched
/// over the whole of it.
fn picture(place: Place, players: usize) -> Place {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    if players > 2 {
        return place;
    }
    let (wide, high) = (width.min(height * 4 / 3), height.min(width * 3 / 4));
    let (left, top) = (place.left + (width - wide) / 2, place.top + (height - high) / 2);
    Place { left, top, right: left + wide, bottom: top + high }
}

#[cfg(test)]
mod tests {
    use platform::Os;

    use super::*;

    const SCREEN: Place = Place { left: 0, top: 0, right: 1920, bottom: 1080 };

    /// `players` at a table on an invented PC, the first with the one pad there.
    fn table(machine: &Machine, players: usize, test: impl FnOnce(&mut Table<'_>, &DeviceId)) {
        let pad = machine.pad_reader.pads().remove(0);
        let job = Job { players: vec![pad_name(&pad)], ..Job::default() };
        let mut table = Table::new(machine, &job, players).unwrap();
        assert!(!table.on_pad(&pad.device, PadEvent::Added));
        test(&mut table, &pad.device);
    }

    fn machine() -> (tempfile::TempDir, Machine) {
        let folder = tempfile::tempdir().unwrap();
        let machine = platform::fake(folder.path(), Os::Linux);
        (folder, machine)
    }

    fn calls(machine: &Machine) -> Vec<String> {
        let calls = machine.fake.as_ref().unwrap().calls();
        calls.into_iter().filter(|call| call.starts_with("stylus: ")).collect()
    }

    const FRAMES: Duration = Duration::from_millis(100);

    #[test]
    fn the_picture_of_a_touch_screen_is_where_melonds_draws_it() {
        let at = |player, players| {
            let place = picture(place_of(player, players, 2, SCREEN), players);
            (place.left, place.top, place.right, place.bottom)
        };
        assert_eq!(at(1, 1), (600, 540, 1320, 1080));
        assert_eq!((at(1, 2), at(2, 2)), ((120, 540, 840, 1080), (1080, 540, 1800, 1080)));
        assert_eq!((at(3, 3), at(4, 4)), ((1280, 540, 1920, 1080), (1440, 540, 1920, 1080)));
    }

    #[test]
    fn the_right_stick_moves_and_r2_touches() {
        let (_folder, machine) = machine();
        table(&machine, 1, |table, pad| {
            table.draw(FRAMES);
            assert_eq!(calls(&machine), ["stylus: open"], "no arrow before it is asked for");
            let axis = |axis, value| PadEvent::Axis { axis, value };
            table.on_pad(pad, axis(PadAxis::RightX, 4000));
            table.draw(FRAMES);
            assert_eq!(calls(&machine).len(), 1, "a stick at rest");
            table.on_pad(pad, axis(PadAxis::RightX, i16::MAX));
            table.draw(FRAMES);
            table.on_pad(pad, axis(PadAxis::RightX, 0));
            table.on_pad(pad, axis(PadAxis::R2, i16::MAX));
            table.draw(FRAMES);
            table.on_pad(pad, axis(PadAxis::R2, 0));
            table.draw(FRAMES);
            let at = "Some((1039, 810))";
            let expected = [
                "open".into(),
                format!("arrow 1 {at}"),
                format!("touch 1 {at}"),
                format!("arrow 1 {at}"),
                format!("touch 1 {at}"),
                "touch 1 None".into(),
                format!("arrow 1 {at}"),
            ];
            assert_eq!(calls(&machine), expected.map(|call| format!("stylus: {call}")));

            // Pushed for ever, it stays on the touch screen.
            table.on_pad(pad, axis(PadAxis::RightX, i16::MAX));
            table.on_pad(pad, axis(PadAxis::RightY, i16::MIN));
            for _ in 0..200 {
                table.draw(FRAMES);
            }
            assert_eq!(table.players[0].place(), (1319, 540));
        });
    }

    #[test]
    fn a_touch_ends_when_the_game_leaves_the_front_or_the_pad_goes() {
        let (_folder, machine) = machine();
        table(&machine, 1, |table, pad| {
            let press = PadEvent::Button { button: PadButton::R3, is_down: true };
            table.on_pad(pad, press);
            table.draw(FRAMES);
            assert!(table.players[0].is_down);
            table.come_to_front(false);
            table.draw(FRAMES);
            assert!(!table.players[0].is_down && !table.players[0].is_shown);
            table.on_pad(pad, press);
            table.draw(FRAMES);
            assert!(!table.players[0].is_down, "it is not for the game");
            table.come_to_front(true);
            table.on_pad(pad, press);
            table.draw(FRAMES);
            table.on_pad(pad, PadEvent::Gone);
            table.draw(FRAMES);
            assert!(!table.players[0].is_down);
        });
    }

    #[test]
    fn l3_is_for_one_player_and_a_worn_stick_counts_once() {
        let (_folder, machine) = machine();
        let press = PadEvent::Button { button: PadButton::L3, is_down: true };
        table(&machine, 1, |table, pad| {
            assert_eq!([table.on_pad(pad, press), table.on_pad(pad, press)], [true, false]);
        });
        table(&machine, 2, |table, pad| assert!(!table.on_pad(pad, press)));
    }

    #[test]
    fn mice_are_shared_out_once_a_second_one_is_used() {
        let (_folder, machine) = machine();
        table(&machine, 2, |table, _| {
            let moves = |mouse, dx| MouseEvent { mouse, dx, ..MouseEvent::default() };
            let clicks = |mouse, left| MouseEvent { mouse, left: Some(left), ..MouseEvent::default() };
            table.on_mouse(moves(7, 39));
            table.on_mouse(moves(8, 50));
            table.on_mouse(clicks(8, true));
            table.on_mouse(clicks(8, false));
            assert_eq!(calls(&machine), ["stylus: open"], "one mouse is the pointer of the PC");
            table.on_mouse(clicks(7, true));
            table.on_mouse(clicks(7, false));
            table.on_mouse(moves(7, -10));
            table.on_mouse(clicks(7, true));
            let last = &calls(&machine)[1..];
            assert_eq!(last, ["stylus: hold mice", "stylus: touch 2 Some((1430, 810))"]);
            // Unplugged, its finger goes up, and the next mouse is his.
            table.on_mouse(MouseEvent { mouse: 7, is_unplugged: true, ..MouseEvent::default() });
            table.draw(FRAMES);
            assert!(!table.players[1].is_down);
            table.on_mouse(clicks(9, true));
            assert_eq!(table.mice.owners[&9], 1);
        });
    }

    #[test]
    fn it_ends_with_the_game() {
        let (_folder, machine) = machine();
        table(&machine, 1, |table, _| {
            let mut turns = 0;
            table.run(
                &mut || {
                    turns += 1;
                    turns < 4
                },
                &|_| true,
                &mut || true,
            );
        });
    }
}
