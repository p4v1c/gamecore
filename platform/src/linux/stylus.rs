//! Linux: mice through evdev, one virtual touch screen per player through uinput, arrows as small X windows.

mod arrows;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::{fd::AsFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::OFlags,
    ioctl::{IntegerSetter, NoArg, Opcode, ioctl},
};

use super::game_windows::desk::Desk;
use crate::{Error, MouseEvent, Place, Result, Stylus, StylusDesk};
use arrows::Arrows;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const KEY_A: u16 = 30;
const BTN_LEFT: u16 = 0x110;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const INPUT_PROP_DIRECT: u16 = 1;

// linux/input.h, linux/uinput.h.
const EVIOCGRAB: Opcode = 0x4004_4590;
const UI_SET_EVBIT: Opcode = 0x4004_5564;
const UI_SET_KEYBIT: Opcode = 0x4004_5565;
const UI_SET_ABSBIT: Opcode = 0x4004_5567;
const UI_SET_PROPBIT: Opcode = 0x4004_556e;
const UI_DEV_CREATE: Opcode = 0x5501;

/// `struct input_event`: the time, then type, code and value.
const EVENT: usize = 24;
const AXES: usize = 64;
/// Our own devices: never taken for a mouse.
const OURS: &str = "gc-";
const LOOK_FOR_MICE: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct LinuxStylus;

impl Stylus for LinuxStylus {
    fn open(&self, screen: Place) -> Result<Box<dyn StylusDesk>> {
        Ok(Box::new(LinuxDesk {
            screen,
            arrows: Arrows::open()?,
            fingers: BTreeMap::new(),
            mice: BTreeMap::new(),
            is_held: false,
            looked: None,
        }))
    }
}

struct LinuxDesk {
    screen: Place,
    arrows: Arrows,
    fingers: BTreeMap<usize, TouchScreen>,
    /// By the number of its `/dev/input/event*`.
    mice: BTreeMap<u64, File>,
    is_held: bool,
    looked: Option<Instant>,
}

impl StylusDesk for LinuxDesk {
    fn mice(&mut self, limit: Duration) -> Result<Vec<MouseEvent>> {
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK_FOR_MICE) {
            self.looked = Some(Instant::now());
            self.look_for_mice();
        }
        if self.mice.is_empty() {
            thread::sleep(limit);
            return Ok(Vec::new());
        }
        let mut waited: Vec<_> =
            self.mice.values().map(|mouse| PollFd::from_borrowed_fd(mouse.as_fd(), PollFlags::IN)).collect();
        let limit = Timespec::try_from(limit).map_err(Error::other)?;
        match poll(&mut waited, Some(&limit)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(Error::other(error)),
        }
        drop(waited);
        let mut events = Vec::new();
        self.mice.retain(|number, mouse| match read_mouse(*number, mouse) {
            Ok(read) => {
                events.extend(read);
                true
            }
            Err(_) => {
                events.push(MouseEvent { mouse: *number, is_unplugged: true, ..MouseEvent::default() });
                false
            }
        });
        Ok(events)
    }

    fn hold_mice(&mut self, is_held: bool) -> Result<()> {
        self.is_held = is_held;
        for mouse in self.mice.values() {
            grab(mouse, is_held);
        }
        Ok(())
    }

    fn touch(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        let is_down = self.fingers.get(&player).is_some_and(|finger| finger.is_down);
        if let Some((x, y)) = at {
            if !self.fingers.contains_key(&player) {
                self.fingers.insert(player, TouchScreen::new(player, self.screen)?);
            }
            return self.fingers.get_mut(&player).map_or(Ok(()), |finger| finger.press(x, y));
        }
        if !is_down {
            return Ok(());
        }
        self.fingers.get_mut(&player).map_or(Ok(()), TouchScreen::lift)?;
        // The one pointer of the display followed the finger: out of the picture, unless a finger drags it.
        if !self.fingers.values().any(|finger| finger.is_down) {
            Desk::open()?.move_pointer(self.screen.right - 1, self.screen.bottom - 1)?;
        }
        Ok(())
    }

    fn arrow(&mut self, player: usize, at: Option<(i32, i32)>) -> Result<()> {
        if at.is_some() && !self.fingers.contains_key(&player) {
            // Now, and not at the first touch: the display takes a moment to see a new device.
            self.fingers.insert(player, TouchScreen::new(player, self.screen)?);
        }
        self.arrows.put(player, at)
    }
}

impl LinuxDesk {
    fn look_for_mice(&mut self) {
        for (number, path) in mice_in(Path::new("/sys/class/input")) {
            if self.mice.contains_key(&number) {
                continue;
            }
            let flags = OFlags::NONBLOCK.bits().cast_signed();
            if let Ok(mouse) = OpenOptions::new().read(true).custom_flags(flags).open(path) {
                if self.is_held {
                    grab(&mouse, true);
                }
                self.mice.insert(number, mouse);
            }
        }
    }
}

fn grab(mouse: &File, is_held: bool) {
    // SAFETY: EVIOCGRAB takes an int by value.
    let asked = unsafe { IntegerSetter::<EVIOCGRAB>::new_usize(usize::from(is_held)) };
    // SAFETY: it reads and writes no memory of ours.
    if let Err(error) = unsafe { ioctl(mouse, asked) } {
        log::debug!("a mouse is not taken: {error}");
    }
}

/// Every mouse: it moves and clicks. One that also has letters is a keyboard with a pointer in it, and held
/// it would type no more.
fn mice_in(folder: &Path) -> Vec<(u64, PathBuf)> {
    let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name.strip_prefix("event").and_then(|number| number.parse().ok()) else {
            continue;
        };
        let device = entry.path().join("device");
        let (moves, keys) = (read(device.join("capabilities/rel")), read(device.join("capabilities/key")));
        let is_mouse = has_bit(&moves, REL_X) && has_bit(&moves, REL_Y) && has_bit(&keys, BTN_LEFT);
        if is_mouse && !has_bit(&keys, KEY_A) && !read(device.join("name")).starts_with(OURS) {
            found.push((number, Path::new("/dev/input").join(name)));
        }
    }
    found
}

/// In words of 64 bits, the highest first: `1f0000 0 3`.
fn has_bit(words: &str, bit: u16) -> bool {
    let word = words.split_whitespace().rev().nth(usize::from(bit / 64));
    word.and_then(|word| u64::from_str_radix(word, 16).ok()).is_some_and(|word| word >> (bit % 64) & 1 == 1)
}

/// What waits on this mouse, one event for each move or click. An error: it is unplugged.
fn read_mouse(number: u64, mut mouse: &File) -> std::io::Result<Vec<MouseEvent>> {
    let mut bytes = [0; EVENT * 64];
    let read = match mouse.read(&mut bytes) {
        Err(error) if error.kind() == ErrorKind::WouldBlock => 0,
        read => read?,
    };
    Ok(events_of(number, bytes.get(..read).unwrap_or_default()))
}

fn events_of(mouse: u64, bytes: &[u8]) -> Vec<MouseEvent> {
    let (events, _) = bytes.as_chunks::<EVENT>();
    let read = events.iter().filter_map(|event| {
        let [.., k0, k1, c0, c1, v0, v1, v2, v3] = *event;
        let value = i32::from_ne_bytes([v0, v1, v2, v3]);
        let none = MouseEvent { mouse, ..MouseEvent::default() };
        match (u16::from_ne_bytes([k0, k1]), u16::from_ne_bytes([c0, c1])) {
            (EV_REL, REL_X) => Some(MouseEvent { dx: value, ..none }),
            (EV_REL, REL_Y) => Some(MouseEvent { dy: value, ..none }),
            (EV_KEY, BTN_LEFT) if value < 2 => Some(MouseEvent { left: Some(value == 1), ..none }),
            _ => None,
        }
    });
    read.collect()
}

/// A touch screen as large as the TV, with one finger. One per player: melonDS reads the first finger of a
/// device only. The kernel removes it with the file.
struct TouchScreen {
    device: File,
    screen: Place,
    is_down: bool,
    touches: i32,
}

impl TouchScreen {
    fn new(player: usize, screen: Place) -> Result<Self> {
        let flags = OFlags::NONBLOCK.bits().cast_signed();
        let mut device = OpenOptions::new().write(true).custom_flags(flags).open("/dev/uinput")?;
        allow::<UI_SET_EVBIT>(&device, EV_KEY)?;
        allow::<UI_SET_EVBIT>(&device, EV_ABS)?;
        allow::<UI_SET_KEYBIT>(&device, BTN_TOUCH)?;
        allow::<UI_SET_PROPBIT>(&device, INPUT_PROP_DIRECT)?;
        for (code, _) in highest(screen) {
            allow::<UI_SET_ABSBIT>(&device, code)?;
        }
        device.write_all(&description(player, screen))?;
        // SAFETY: UI_DEV_CREATE takes nothing.
        let asked = unsafe { NoArg::<UI_DEV_CREATE>::new() };
        // SAFETY: it reads and writes no memory of ours.
        unsafe { ioctl(&device, asked) }.map_err(Error::other)?;
        Ok(Self { device, screen, is_down: false, touches: 0 })
    }

    fn press(&mut self, x: i32, y: i32) -> Result<()> {
        let mut events = vec![(EV_ABS, ABS_MT_SLOT, 0)];
        if !self.is_down {
            self.touches = self.touches % 65_000 + 1;
            events.push((EV_ABS, ABS_MT_TRACKING_ID, self.touches));
        }
        self.is_down = true;
        let (x, y) = (x - self.screen.left, y - self.screen.top);
        events.extend([(EV_ABS, ABS_MT_POSITION_X, x), (EV_ABS, ABS_MT_POSITION_Y, y)]);
        self.send(events)
    }

    fn lift(&mut self) -> Result<()> {
        self.is_down = false;
        self.send(vec![(EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, -1)])
    }

    fn send(&mut self, mut events: Vec<(u16, u16, i32)>) -> Result<()> {
        events.extend([(EV_KEY, BTN_TOUCH, i32::from(self.is_down)), (EV_SYN, 0, 0)]);
        let mut bytes = Vec::with_capacity(events.len() * EVENT);
        for (kind, code, value) in events {
            bytes.extend([0; 16]);
            bytes.extend(kind.to_ne_bytes());
            bytes.extend(code.to_ne_bytes());
            bytes.extend(value.to_ne_bytes());
        }
        self.device.write_all(&bytes).map_err(Error::from)
    }
}

/// The axes of a touch screen, with the last value of each.
fn highest(screen: Place) -> [(u16, i32); 6] {
    let (width, height) = (screen.right - screen.left - 1, screen.bottom - screen.top - 1);
    [
        (ABS_X, width),
        (ABS_Y, height),
        (ABS_MT_SLOT, 0),
        (ABS_MT_POSITION_X, width),
        (ABS_MT_POSITION_Y, height),
        (ABS_MT_TRACKING_ID, 65_535),
    ]
}

/// `struct uinput_user_dev`: the name on 80 bytes, bus, vendor, product, version, no force feedback, then
/// four tables of 64 axes, of which only the highest values are not zero.
fn description(player: usize, screen: Place) -> Vec<u8> {
    let mut bytes = format!("{OURS}touch-p{player}").into_bytes();
    bytes.resize(80, 0);
    // A USB device of the numbers pid.codes keeps for private use.
    for number in [3_u16, 0x1209, 0x5d50, 1] {
        bytes.extend(number.to_ne_bytes());
    }
    bytes.extend(0_u32.to_ne_bytes());
    let highest = highest(screen);
    for axis in 0..AXES * 4 {
        let found = highest.iter().find(|(code, _)| usize::from(*code) == axis);
        bytes.extend(found.map_or(0, |(_, value)| *value).to_ne_bytes());
    }
    bytes
}

fn allow<const OPCODE: Opcode>(device: &File, code: u16) -> Result<()> {
    // SAFETY: the requests above that are given here all take an int by value.
    let asked = unsafe { IntegerSetter::<OPCODE>::new_usize(code.into()) };
    // SAFETY: it reads and writes no memory of ours.
    unsafe { ioctl(device, asked) }.map_err(Error::other)
}
