//! The one thread that calls SDL: it opens each pad as it arrives, keeps a snapshot, and sends what is
//! pressed. Port of the present `platform/gamepads.py`. Spec 06 §1.1.

use std::{
    collections::{HashMap, HashSet},
    ffi::{CString, c_int},
    sync::{Arc, mpsc::SyncSender},
    thread,
    time::{Duration, Instant},
};

use super::{
    Shared, bus_of,
    events::{self, GUIDE, SdlEvent},
    library::{Bind, Controller, EventBytes, Joystick, Sdl2, text},
    lock, normalize_address, without_checksum,
};
use crate::{
    Battery, Counts, DeviceId, Error, PadButton, PadEvent, PadFacts, PadInfo, RawInput, Result, SdlVersion,
};

/// `SDL_INIT_JOYSTICK | SDL_INIT_GAMECONTROLLER`.
pub const PADS: u32 = 0x200 | 0x2000;
/// SDL's own wait looks a thousand times a second while a pad is open. The systems keep what was pressed
/// between two looks, and a press lasts five times this.
const LOOK_EVERY: Duration = Duration::from_millis(8);
/// The same without a pad: only an arrival is waited for.
const LOOK_FOR_PADS_EVERY: Duration = Duration::from_millis(100);
/// SDL and the kernel refresh a battery at each report; it changes over minutes.
const REFRESH_EVERY: Duration = Duration::from_secs(5);
/// Fewer buttons than that is no pad: a pedal, a throttle.
const LEAST_BUTTONS: c_int = 4;
/// `SDL_CONTROLLER_BINDTYPE_BUTTON`.
const BOUND_TO_BUTTON: c_int = 1;
/// The driver SDL names in the 15th byte of a GUID: XInput.
const XINPUT: u8 = b'x';

struct Open {
    joystick: &'static Joystick,
    /// `None`: nothing maps it.
    controller: Option<&'static Controller>,
    device: DeviceId,
    /// The joystick button that is the guide button.
    guide: Option<u8>,
}

pub struct Reader {
    sdl: Sdl2,
    facts: Arc<dyn PadFacts>,
    shared: Arc<Shared>,
    open: HashMap<i32, Open>,
    /// Copies made by programs: looked at once.
    ignored: HashSet<i32>,
}

/// The thread. Says through `started` whether SDL answers, then reads until the program ends.
pub fn run(facts: Arc<dyn PadFacts>, shared: Arc<Shared>, started: &SyncSender<Result<()>>) {
    let sdl = match start(facts.as_ref()) {
        Ok(sdl) => sdl,
        Err(error) => {
            let _ = started.send(Err(error));
            return;
        }
    };
    let mut reader = Reader { sdl, facts, shared, open: HashMap::new(), ignored: HashSet::new() };
    // First, so that whoever looks at the pads once this has started sees those that are there.
    reader.open_new();
    let _ = started.send(Ok(()));
    reader.read_for_ever();
}

fn start(facts: &dyn PadFacts) -> Result<Sdl2> {
    let sdl = Sdl2::open(&facts.sdl_library(SdlVersion::Sdl2))?;
    for (name, value) in facts.sdl_hints().iter().chain(facts.reader_hints()) {
        let (name, value) =
            (CString::new(*name).map_err(Error::other)?, CString::new(*value).map_err(Error::other)?);
        // SAFETY: both texts end with a zero and outlive the call, which copies them.
        unsafe { (sdl.set_hint)(name.as_ptr(), value.as_ptr()) };
    }
    if (sdl.init)(PADS) != 0 {
        return Err(sdl.fault());
    }
    Ok(sdl)
}

impl Reader {
    fn read_for_ever(&mut self) {
        let mut next_refresh = Instant::now();
        let mut event = EventBytes::default();
        loop {
            let new_mappings = lock(&self.shared.new_mappings).take();
            if let Some(file) = new_mappings {
                self.read_mappings(&file);
            }
            while (self.sdl.poll_event)(&mut event) != 0 {
                if let Some(event) = events::read(&event) {
                    self.handle(event);
                }
            }
            if Instant::now() >= next_refresh {
                next_refresh = Instant::now() + REFRESH_EVERY;
                self.refresh();
            }
            thread::sleep(if self.open.is_empty() { LOOK_FOR_PADS_EVERY } else { LOOK_EVERY });
        }
    }

    /// Adds a mapping file to SDL's own, and gives the open pads what it says of them.
    fn read_mappings(&mut self, file: &std::path::Path) {
        let Ok(path) = CString::new(file.to_string_lossy().into_owned()) else { return };
        // SAFETY: both texts end with a zero and outlive the call.
        let source = unsafe { (self.sdl.rw_from_file)(path.as_ptr(), c"rb".as_ptr()) };
        // SAFETY: the source is not null; the 1 gives it to SDL, which closes it.
        if source.is_null() || unsafe { (self.sdl.add_mappings)(source, 1) } < 0 {
            log::warn!("pads: {} was not read: {}", file.display(), self.sdl.fault());
            return;
        }
        // The file may also replace the mapping of a pad that had one, its guide button with it: closed here,
        // it is opened again with the new one. spec 06 R32
        for controller in self.open.values_mut().filter_map(|pad| pad.controller.take()) {
            // SAFETY: opened by this thread, and its owner has just let it go.
            unsafe { (self.sdl.close_controller)(controller) };
        }
        self.open_new();
    }

    fn handle(&mut self, event: SdlEvent) {
        match event {
            SdlEvent::Added => self.open_new(),
            SdlEvent::Removed { which } => self.close(which),
            SdlEvent::JoyButton { which, index, is_down } => {
                self.send(which, PadEvent::Raw(RawInput::Button { index, is_down }));
                let Some(pad) = self.open.get(&which) else { return };
                if pad.controller.is_none() {
                    self.send(which, PadEvent::Unmapped { is_down });
                } else if pad.guide == Some(index) {
                    self.send(which, PadEvent::Button { button: PadButton::Guide, is_down });
                }
            }
            SdlEvent::JoyAxis { which, index, value } => {
                self.send(which, PadEvent::Raw(RawInput::Axis { index, value }));
            }
            SdlEvent::JoyHat { which, index, value } => {
                self.send(which, PadEvent::Raw(RawInput::Hat { index, value }));
                if self.open.get(&which).is_some_and(|pad| pad.controller.is_none()) {
                    self.send(which, PadEvent::Unmapped { is_down: value != 0 });
                }
            }
            SdlEvent::PadButton { which, index, is_down } => {
                // SDL holds the guide button down for 250 ms at least, and two quick presses came as one:
                // it is told from the joystick's own button instead. spec 06 R31
                let is_told = index == GUIDE && self.open.get(&which).is_some_and(|pad| pad.guide.is_some());
                if let Some(button) = events::button(index).filter(|_| !is_told) {
                    self.send(which, PadEvent::Button { button, is_down });
                }
            }
            SdlEvent::PadAxis { which, index, value } => {
                if let Some(axis) = events::axis(index) {
                    self.send(which, PadEvent::Axis { axis, value });
                }
            }
        }
    }

    fn send(&self, which: i32, event: PadEvent) {
        if let Some(pad) = self.open.get(&which) {
            self.shared.send(pad.device.clone(), event);
        }
    }

    /// Opens what is not open yet, and opens again as a pad what a new mapping file has just named.
    fn open_new(&mut self) {
        for index in 0..(self.sdl.count)() {
            let which = (self.sdl.id_at)(index);
            let is_mapped = (self.sdl.is_controller)(index) != 0;
            let is_done = match self.open.get(&which) {
                Some(open) => !(is_mapped && open.controller.is_none()),
                None => which < 0 || self.ignored.contains(&which),
            };
            if !is_done {
                self.open(index, which, is_mapped);
            }
        }
    }

    fn open(&mut self, index: c_int, which: i32, is_mapped: bool) {
        let Some(joystick) = (self.sdl.open_joystick)(index) else {
            log::warn!("pads: number {which} cannot be read: {}", self.sdl.fault());
            return;
        };
        let controller = is_mapped.then(|| (self.sdl.open_controller)(index)).flatten();
        let mut pad = self.describe(index, which, joystick, controller);
        if self.facts.is_ignored(&pad) {
            self.ignored.insert(which);
            self.close_handles(joystick, controller);
            return;
        }
        pad.battery = self.battery_of(&pad, joystick);
        let guide = controller.and_then(|controller| self.guide_of(controller));
        let device = pad.device.clone();
        let before = self.open.insert(which, Open { joystick, controller, device: device.clone(), guide });
        let is_new = self.shared.keep(pad);
        if let Some(before) = before {
            // Mapped since: one handle is enough.
            self.close_handles(before.joystick, before.controller);
        }
        if is_new {
            self.shared.send(device, PadEvent::Added);
        }
    }

    fn describe(
        &self,
        index: c_int,
        which: i32,
        joystick: &Joystick,
        controller: Option<&Controller>,
    ) -> PadInfo {
        let sdl = &self.sdl;
        let guid = (sdl.guid_at)(index);
        let buttons = (sdl.buttons)(joystick);
        let axes = (sdl.axes)(joystick).max(0);
        let small = |count: c_int| u8::try_from(count.max(0)).unwrap_or(u8::MAX);
        let path = sdl.path(joystick);
        // The kernel's own number where there is one: the order of the pads is then the one of the system,
        // also for those that were there before the server.
        let device = if path.starts_with("/dev/input/event") { path.clone() } else { format!("sdl{which}") };
        let mut pad = PadInfo {
            device: DeviceId(device),
            name: text((sdl.name)(joystick)),
            vendor: (sdl.vendor_at)(index),
            product: (sdl.product_at)(index),
            address: normalize_address(&text((sdl.serial)(joystick))),
            bus: bus_of(guid.0),
            is_pad: is_pad((sdl.kind)(joystick), buttons, controller.is_some()),
            has_guide: controller.is_some_and(|it| (sdl.has_button)(it, c_int::from(GUIDE)) != 0),
            guid: without_checksum(&guid.to_hex()),
            counts: Counts { buttons: small(buttons), axes: small(axes), hats: small((sdl.hats)(joystick)) },
            rest: self.rest_of(joystick),
            path,
            xinput_slot: (guid.0[14] == XINPUT)
                .then(|| u8::try_from((sdl.player_index)(joystick)).ok())
                .flatten(),
            battery: None,
        };
        if pad.address.is_none() {
            pad.address = self.facts.address_of(&pad).as_deref().and_then(normalize_address);
        }
        pad
    }

    fn guide_of(&self, controller: &Controller) -> Option<u8> {
        let Bind { kind, value, .. } = (self.sdl.bind_of)(controller, c_int::from(GUIDE));
        (kind == BOUND_TO_BUTTON).then(|| u8::try_from(value).ok()).flatten()
    }

    fn close(&mut self, which: i32) {
        self.ignored.remove(&which);
        let Some(open) = self.open.remove(&which) else { return };
        self.close_handles(open.joystick, open.controller);
        self.shared.forget(&open.device);
        self.shared.send(open.device, PadEvent::Gone);
    }

    fn close_handles(&self, joystick: &'static Joystick, controller: Option<&'static Controller>) {
        if let Some(controller) = controller {
            // SAFETY: opened by this thread, and its owner has just been taken out of `open`.
            unsafe { (self.sdl.close_controller)(controller) };
        }
        // SAFETY: as above.
        unsafe { (self.sdl.close_joystick)(joystick) };
    }

    /// The charge, and where the axes rest: SDL corrects that with the first report of a pad, which is late for
    /// those that say nothing until they are touched.
    fn refresh(&self) {
        let mut pads = self.shared.snapshot();
        for pad in &mut pads {
            let open = self.open.values().find(|open| open.device == pad.device);
            if let Some(open) = open {
                pad.battery = self.battery_of(pad, open.joystick);
                pad.rest = self.rest_of(open.joystick);
                self.shared.keep(pad.clone());
            }
        }
    }

    fn rest_of(&self, joystick: &Joystick) -> Vec<i16> {
        let axes = (self.sdl.axes)(joystick).max(0);
        let rest = (0..axes).map(|axis| {
            let mut value = 0;
            (self.sdl.rest)(joystick, axis, &mut value);
            value
        });
        rest.collect()
    }

    fn battery_of(&self, pad: &PadInfo, joystick: &Joystick) -> Option<Battery> {
        self.facts.battery_of(pad).or_else(|| battery_at((self.sdl.power)(joystick)))
    }
}

/// `SDL_JoystickPowerLevel`, at the top of each band. Wired and unknown give no battery. spec 06 §1.6
fn battery_at(level: c_int) -> Option<Battery> {
    let percent = match level {
        0 => 5,
        1 => 20,
        2 => 60,
        3 | 5 => 100,
        _ => return None,
    };
    Some(Battery { percent, charging: None })
}

/// Takes a player's place: SDL maps it, or it is of no known kind and has the buttons of a pad. Wheels,
/// flight sticks and throttles never do. `kind` is an `SDL_JoystickType`.
fn is_pad(kind: c_int, buttons: c_int, is_mapped: bool) -> bool {
    is_mapped || (matches!(kind, 0 | 1) && buttons >= LEAST_BUTTONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 06 R5
    #[test]
    fn a_wheel_is_no_player_whatever_its_buttons() {
        assert!(!is_pad(2, 20, false));
        assert!(!is_pad(0, 2, false));
        assert!(is_pad(0, 10, false));
        assert!(is_pad(3, 10, true));
    }

    // spec 06 R41
    #[test]
    fn a_cable_and_an_unknown_level_are_no_battery() {
        assert_eq!(battery_at(1).unwrap().percent, 20);
        assert_eq!(battery_at(4), None);
        assert_eq!(battery_at(-1), None);
    }

    // spec 06 R32
    #[cfg(feature = "fake")]
    #[test]
    fn a_pad_mapped_again_has_its_new_guide_button_at_once() {
        use super::super::library::invented;

        let shared = Arc::new(Shared::default());
        let (sender, events) = std::sync::mpsc::channel();
        *lock(&shared.listener) = Some(sender);
        let facts = crate::fake::machine(std::path::Path::new("."), crate::Os::Linux).pad_facts;
        invented::map_guide_to(5);
        let sdl = invented::sdl2().unwrap();
        let mut reader = Reader { sdl, facts, shared, open: HashMap::new(), ignored: HashSet::new() };
        reader.open_new();

        let guides_after = |reader: &mut Reader, index| {
            let _ = events.try_iter().count();
            reader.handle(SdlEvent::JoyButton { which: invented::PAD, index, is_down: true });
            let guide = PadEvent::Button { button: PadButton::Guide, is_down: true };
            events.try_iter().filter(|(_, event)| *event == guide).count()
        };
        assert_eq!([5, 10].map(|index| guides_after(&mut reader, index)), [1, 0]);

        invented::map_guide_to(10);
        let _ = events.try_iter().count();
        reader.read_mappings(std::path::Path::new("mappings.txt"));
        assert_eq!(events.try_iter().count(), 0, "it neither left nor came");
        assert_eq!([5, 10].map(|index| guides_after(&mut reader, index)), [0, 1]);
        assert_eq!(invented::handles(), 1);
    }
}
