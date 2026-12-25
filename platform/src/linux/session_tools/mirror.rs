//! A copy of each pad as an Xbox 360 one, for as long as a game runs.
//!
//! A game of Windows that only reads XInput does not see a pad of Sony under Proton. Steam makes such copies
//! too. The real pad is not taken: GameCore goes on reading it.

use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::OFlags,
    ioctl::{self, IntegerSetter, Ioctl, IoctlOutput, NoArg, Opcode, ioctl, opcode},
};

use super::xbox::{
    BTN_SOUTH, EV_ABS, EV_KEY, Event, HATS, Ranges, STICK, STICKS, TRIGGER, TRIGGERS, at_rest, buttons,
    translate,
};
use crate::{Error, PadMirror, Result, linux::pads::VIRTUAL_PAD};

const DEVICES: &str = "/sys/class/input";
const UINPUT: &str = "/dev/uinput";
const NAME: &[u8] = b"Microsoft X-Box 360 pad";
/// Bus, vendor, product, version: a wired one, as its driver writes them.
const IDENTITY: [u16; 4] = [0x03, 0x045e, 0x028e, 0x0110];
const MOST_PLAYERS: usize = 4;
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// Microsoft's are XInput already, and Valve's are copies made by Steam.
const LEFT_ALONE: [u16; 2] = [0x045e, 0x28de];
/// Hidden also when they come later: DualShock 4, its second version, its dongle, DualSense, DualSense Edge.
const SONY: [(u16, u16); 5] =
    [(0x054c, 0x05c4), (0x054c, 0x09cc), (0x054c, 0x0ba0), (0x054c, 0x0ce6), (0x054c, 0x0df2)];

/// `struct input_event`: two numbers for the time, then kind, code, value.
const EVENT_SIZE: usize = 24;
/// Axes `struct uinput_user_dev` has a place for.
const EVERY_AXIS: usize = 64;

const UI: u8 = b'U';
const SET_KIND: Opcode = opcode::write::<i32>(UI, 100);
const SET_BUTTON: Opcode = opcode::write::<i32>(UI, 101);
const SET_AXIS: Opcode = opcode::write::<i32>(UI, 103);
const SET_PLACE: Opcode = opcode::write::<*const u8>(UI, 108);
const CREATE: Opcode = opcode::none(UI, 1);

/// Copies the pads that are there and those that come, until it is dropped.
pub fn start() -> Result<PadMirror> {
    // First: hiding the pads without a copy would leave the game with none.
    drop(OpenOptions::new().write(true).open(UINPUT)?);
    let mut hidden = SONY.to_vec();
    for pad in find_pads(Path::new(DEVICES)) {
        if !hidden.contains(&pad.model) {
            hidden.push(pad.model);
        }
    }
    let is_over = Arc::new(AtomicBool::new(false));
    let mut mirror = Mirror {
        hidden: hidden.clone(),
        players: Vec::new(),
        refused: BTreeSet::new(),
        is_over: is_over.clone(),
    };
    let thread = thread::Builder::new().name("pad mirror".into()).spawn(move || mirror.run())?;
    Ok(PadMirror { hidden, running: Box::new(Guard { is_over, thread: Some(thread) }) })
}

struct Guard {
    is_over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Pad {
    /// Grows with each device that is plugged in.
    number: u32,
    node: PathBuf,
    name: String,
    model: (u16, u16),
}

/// In the order they were connected. Only those with the usual layout: another one would be copied wrong.
fn find_pads(devices: &Path) -> Vec<Pad> {
    let nodes = fs::read_dir(devices).into_iter().flatten().flatten().map(|entry| entry.file_name());
    let events = nodes.filter(|node| node.as_encoded_bytes().starts_with(b"event"));
    let read = |file: PathBuf| fs::read_to_string(file).unwrap_or_default().trim().to_owned();
    let mut pads: Vec<Pad> = events
        .filter_map(|node| {
            let folder = devices.join(&node).join("device");
            let id = |name: &str| u16::from_str_radix(&read(folder.join("id").join(name)), 16).ok();
            let model = (id("vendor")?, id("product")?);
            let (keys, axes) = (read(folder.join("capabilities/key")), read(folder.join("capabilities/abs")));
            let is_usual = has(&keys, BTN_SOUTH) && STICKS.iter().all(|axis| has(&axes, *axis));
            let is_copy = read(folder.join("phys")).starts_with(VIRTUAL_PAD);
            if !is_usual || is_copy || LEFT_ALONE.contains(&model.0) {
                return None;
            }
            let input = folder.canonicalize().ok()?;
            let number = input.file_name()?.to_str()?.strip_prefix("input").and_then(|it| it.parse().ok());
            Some(Pad {
                number: number.unwrap_or_default(),
                node: Path::new("/dev/input").join(node),
                name: read(folder.join("name")),
                model,
            })
        })
        .collect();
    pads.sort();
    pads
}

/// `bitmap`: words of 64 bits in hexadecimal, the highest first.
fn has(bitmap: &str, bit: u16) -> bool {
    let word = bitmap.split_whitespace().rev().nth(usize::from(bit / 64));
    word.and_then(|word| u64::from_str_radix(word, 16).ok()).is_some_and(|word| word >> (bit % 64) & 1 == 1)
}

struct Mirror {
    hidden: Vec<(u16, u16)>,
    /// A copy stays when its pad goes: the next one to come takes it, and a pad that lost its battery is the
    /// same player again.
    players: Vec<(XboxPad, Option<Source>)>,
    /// Said once.
    refused: BTreeSet<PathBuf>,
    is_over: Arc<AtomicBool>,
}

impl Mirror {
    fn run(&mut self) {
        let mut next_look = Instant::now();
        while !self.is_over.load(Ordering::Relaxed) {
            if Instant::now() >= next_look {
                self.find_new_pads();
                next_look = Instant::now() + LOOK_AGAIN;
            }
            for player in self.wait() {
                self.copy(player);
            }
        }
    }

    fn find_new_pads(&mut self) {
        for pad in find_pads(Path::new(DEVICES)) {
            let is_known = self.players.iter().any(|(_, it)| it.as_ref().is_some_and(|it| it.pad == pad));
            // One the game sees would be two pads with its copy.
            if is_known || !self.hidden.contains(&pad.model) {
                continue;
            }
            let free = self.players.iter().position(|(_, source)| source.is_none());
            if free.is_none() && self.players.len() >= MOST_PLAYERS {
                return;
            }
            let source = match Source::open(&pad) {
                Ok(source) => source,
                Err(error) => {
                    if self.refused.insert(pad.node.clone()) {
                        eprintln!("{} ({}) cannot be read: {error}", pad.name, pad.node.display());
                    }
                    continue;
                }
            };
            let player = free.unwrap_or(self.players.len());
            match self.players.get_mut(player) {
                Some((_, place)) => *place = Some(source),
                None => match XboxPad::new(player + 1) {
                    Ok(copy) => self.players.push((copy, Some(source))),
                    Err(error) => {
                        eprintln!("no Xbox pad could be made: {error}");
                        return self.is_over.store(true, Ordering::Relaxed);
                    }
                },
            }
            println!("player {}: {} is an Xbox pad for this game", player + 1, pad.name);
        }
    }

    /// The players whose pad says something.
    fn wait(&self) -> Vec<usize> {
        let sources: Vec<(usize, &Source)> =
            self.players.iter().enumerate().filter_map(|(at, (_, it))| Some((at, it.as_ref()?))).collect();
        let mut asked: Vec<PollFd<'_>> =
            sources.iter().map(|(_, source)| PollFd::new(&source.file, PollFlags::IN)).collect();
        let limit = Timespec { tv_sec: 0, tv_nsec: 500_000_000 };
        if poll(&mut asked, Some(&limit)).is_err() {
            return Vec::new();
        }
        let answers = sources.iter().zip(&asked);
        answers.filter(|(_, asked)| !asked.revents().is_empty()).map(|((at, _), _)| *at).collect()
    }

    fn copy(&mut self, player: usize) {
        let Some((copy, place)) = self.players.get_mut(player) else { return };
        let Some(source) = place else { return };
        match source.read() {
            Ok(events) => {
                let said: Vec<Event> =
                    events.into_iter().filter_map(|event| translate(event, &source.ranges)).collect();
                if let Err(error) = copy.say(&said) {
                    eprintln!("player {}: {error}", player + 1);
                }
            }
            Err(_) => {
                println!("player {}: {} is gone", player + 1, source.pad.name);
                *place = None;
                // Else the last direction is held for ever.
                let _ = copy.say(&at_rest());
            }
        }
    }
}

struct Source {
    pad: Pad,
    file: File,
    ranges: Ranges,
}

impl Source {
    fn open(pad: &Pad) -> io::Result<Self> {
        let flags = OFlags::NONBLOCK.bits().cast_signed();
        let file = OpenOptions::new().read(true).custom_flags(flags).open(&pad.node)?;
        let mut ranges = Ranges::new();
        for axis in STICKS.into_iter().chain(TRIGGERS).chain(HATS) {
            // SAFETY: the question is described as the kernel defines EVIOCGABS, with room for its answer.
            let Ok([_, low, high, ..]) = (unsafe { ioctl(&file, AxisInfo { axis, answer: [0; 6] }) }) else {
                continue;
            };
            // The kernel answers zeros for an axis the pad does not have.
            if high > low {
                ranges.insert(axis, low..=high);
            }
        }
        Ok(Self { pad: pad.clone(), file, ranges })
    }

    fn read(&mut self) -> io::Result<Vec<Event>> {
        let mut bytes = [0; EVENT_SIZE * 64];
        let length = match self.file.read(&mut bytes) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => 0,
            Err(error) => return Err(error),
        };
        Ok(bytes
            .get(..length)
            .unwrap_or_default()
            .as_chunks::<EVENT_SIZE>()
            .0
            .iter()
            .filter_map(|bytes| event_of(bytes))
            .collect())
    }
}

fn event_of(bytes: &[u8]) -> Option<Event> {
    let short = |at: usize| Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    Some((short(16)?, short(18)?, i32::from_ne_bytes(bytes.get(20..24)?.try_into().ok()?)))
}

fn bytes_of((kind, code, value): &Event) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    bytes.extend(kind.to_ne_bytes());
    bytes.extend(code.to_ne_bytes());
    bytes.extend(value.to_ne_bytes());
    bytes
}

/// `EVIOCGABS`: value, lowest, highest, and three more.
struct AxisInfo {
    axis: u16,
    answer: [i32; 6],
}

// SAFETY: the number of the question holds the size of `answer`, which is where the kernel writes.
unsafe impl Ioctl for AxisInfo {
    type Output = [i32; 6];
    const IS_MUTATING: bool = true;

    fn opcode(&self) -> Opcode {
        opcode::read::<[i32; 6]>(b'E', 0x40 + self.axis as u8)
    }

    fn as_ptr(&mut self) -> *mut rustix::ffi::c_void {
        self.answer.as_mut_ptr().cast()
    }

    unsafe fn output_from_ptr(
        _: IoctlOutput,
        answer: *mut rustix::ffi::c_void,
    ) -> rustix::io::Result<[i32; 6]> {
        // SAFETY: the pointer is the one `as_ptr` gave.
        Ok(unsafe { answer.cast::<[i32; 6]>().read() })
    }
}

/// The kernel takes it away when the file closes, also when this program is killed.
struct XboxPad(File);

impl XboxPad {
    fn new(player: usize) -> Result<Self> {
        let mut file = OpenOptions::new().write(true).open(UINPUT)?;
        for kind in [EV_KEY, EV_ABS] {
            set::<SET_KIND>(&file, kind)?;
        }
        for button in buttons() {
            set::<SET_BUTTON>(&file, button)?;
        }
        for axis in STICKS.into_iter().chain(TRIGGERS).chain(HATS) {
            set::<SET_AXIS>(&file, axis)?;
        }
        let mut place = format!("{VIRTUAL_PAD}/{player}\0").into_bytes();
        // SAFETY: the text ends with a zero and lives through the call below, which copies it.
        let question = unsafe { IntegerSetter::<SET_PLACE>::new_pointer(place.as_mut_ptr().cast()) };
        // SAFETY: as above.
        let asked = unsafe { ioctl(&file, question) };
        asked.map_err(io::Error::from)?;
        file.write_all(&description())?;
        // SAFETY: this question takes nothing.
        let question = unsafe { NoArg::<CREATE>::new() };
        // SAFETY: as above.
        unsafe { ioctl(&file, question) }.map_err(io::Error::from)?;
        Ok(Self(file))
    }

    fn say(&mut self, events: &[Event]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        Ok(self.0.write_all(&events.iter().flat_map(bytes_of).collect::<Vec<_>>())?)
    }
}

fn set<const WHAT: Opcode>(file: &File, value: u16) -> Result<()> {
    // SAFETY: the three questions this is used for take a number.
    let question = unsafe { IntegerSetter::<WHAT>::new_usize(value.into()) };
    // SAFETY: as above.
    let asked = unsafe { ioctl::ioctl(file, question) };
    asked.map_err(io::Error::from).map_err(Error::from)
}

/// `struct uinput_user_dev`: the name in 80 bytes, the identity, the effects, then for every axis its highest,
/// its lowest, its noise and its rest.
fn description() -> Vec<u8> {
    let mut bytes = NAME.to_vec();
    bytes.resize(80, 0);
    bytes.extend(IDENTITY.iter().flat_map(|part| part.to_ne_bytes()));
    bytes.extend(0_u32.to_ne_bytes());
    let table =
        |of_axis: fn(u16) -> i32| (0..EVERY_AXIS as u16).flat_map(move |axis| of_axis(axis).to_ne_bytes());
    bytes.extend(table(|axis| match axis {
        _ if STICKS.contains(&axis) => *STICK.end(),
        _ if TRIGGERS.contains(&axis) => *TRIGGER.end(),
        _ => HATS.contains(&axis).into(),
    }));
    bytes.extend(table(|axis| match axis {
        _ if STICKS.contains(&axis) => *STICK.start(),
        _ => -i32::from(HATS.contains(&axis)),
    }));
    bytes.extend(table(|axis| if STICKS.contains(&axis) { 16 } else { 0 }));
    bytes.extend(table(|axis| if STICKS.contains(&axis) { 128 } else { 0 }));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: &str = "7fdb000000000000 0 0 0 0";
    const AXES: &str = "3003f";

    fn device(root: &Path, number: u32, model: (&str, &str), files: &[(&str, &str)]) {
        let input = root.join(format!("devices/input{number}"));
        fs::create_dir_all(input.join("id")).unwrap();
        fs::create_dir_all(input.join("capabilities")).unwrap();
        let usual = [
            ("id/vendor", model.0),
            ("id/product", model.1),
            ("capabilities/key", KEYS),
            ("capabilities/abs", AXES),
            ("name", "A pad"),
        ];
        for (name, text) in usual.iter().chain(files) {
            fs::write(input.join(name), text).unwrap();
        }
        let node = root.join(format!("class/event{}", 30 - number));
        fs::create_dir_all(&node).unwrap();
        std::os::unix::fs::symlink(input, node.join("device")).unwrap();
    }

    #[test]
    fn the_pads_to_copy_are_found_in_the_order_they_came() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        device(root, 9, ("054c", "09cc"), &[]);
        device(root, 7, ("057e", "2009"), &[]);
        device(root, 1, ("045e", "028e"), &[]);
        device(root, 2, ("054c", "05c4"), &[("phys", "gamecore-virtual-pad/1")]);
        device(root, 3, ("046d", "c52b"), &[("capabilities/abs", "0")]);
        device(root, 4, ("046d", "c52b"), &[("capabilities/abs", "3")]);
        let models: Vec<_> = find_pads(&root.join("class")).into_iter().map(|pad| pad.model).collect();
        assert_eq!(models, [(0x057e, 0x2009), (0x054c, 0x09cc)]);
        assert_eq!(find_pads(&root.join("none")), []);
    }

    #[test]
    fn the_description_is_as_long_as_the_kernel_s() {
        let bytes = description();
        assert_eq!(bytes.len(), 80 + 8 + 4 + 4 * 4 * EVERY_AXIS);
        let number = |at: usize| i32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((number(92), number(92 + 2 * 4), number(92 + 0x10 * 4)), (32767, 255, 1));
        assert_eq!((number(92 + 256), number(92 + 256 + 0x11 * 4)), (-32768, -1));
    }

    #[test]
    fn an_event_goes_through_bytes() {
        let event = (EV_ABS, 4, -32768);
        assert_eq!(event_of(&bytes_of(&event)), Some(event));
        assert_eq!(event_of(&[0; 5]), None);
    }
}
