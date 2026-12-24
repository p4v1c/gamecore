//! The connected pads, their places, and which are set up in the emulators. No waiting and no disk here:
//! `reconcile.rs` does what this says. Spec 06 §1.2, §1.3.

use std::collections::HashMap;

use platform::{Bus, PadInfo};

use super::{
    ConnectedPad,
    names::{NameSource, PadName},
    slots::Slots,
};

/// SDL may not see a pad that has just connected. Some failures last, and each try asks several programs.
const ATTEMPTS: u8 = 5;

/// Whether anybody looks at the pads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Watch {
    /// Not yet, or SDL cannot read them: nothing will ever be set up, and nothing is worth waiting for.
    #[default]
    Off,
    /// The first look is not done: "no pad" is not known yet.
    Starting,
    On,
}

/// Everything that decides what is written in the settings of an emulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footprint {
    player: u8,
    model: (u16, u16),
    name: String,
    twin: u8,
    bus: Bus,
}

#[derive(Debug)]
struct Attempt {
    footprint: Footprint,
    /// 0: done, or given up.
    left: u8,
}

/// A pad to set up now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub pad: ConnectedPad,
    pub footprint: Footprint,
    pub is_last_try: bool,
}

#[derive(Debug, Default)]
pub struct Roster {
    pub watch: Watch,
    pads: Vec<ConnectedPad>,
    slots: Slots,
    attempts: HashMap<String, Attempt>,
    /// Something else than a pad changed what must be written.
    must_redo: bool,
}

impl Roster {
    /// Players first.
    pub fn pads(&self) -> &[ConnectedPad] {
        &self.pads
    }

    pub fn player_of(&self, pad: &PadInfo) -> Option<u8> {
        self.slots.player_of(&place_key(pad))
    }

    pub fn occupied(&self) -> Vec<u8> {
        self.slots.occupied()
    }

    /// Takes the pads that are there now. `None`: nothing to do. Else those who left and held a place.
    pub fn look(&mut self, present: Vec<PadInfo>) -> Option<Vec<(u8, String)>> {
        let mut pads: Vec<ConnectedPad> = Vec::new();
        for device in present {
            // One pad may come as several devices. A pad whose ids are still zero is not filled in yet.
            let is_new = !pads.iter().any(|known| place_key(&known.device) == place_key(&device));
            if device.is_pad && device.vendor != 0 && device.product != 0 && is_new {
                pads.push(ConnectedPad { player: self.player_of(&device), ..ConnectedPad::new(device) });
            }
        }
        let gone: Vec<ConnectedPad> = std::mem::take(&mut self.pads);
        let is_changed = pads.len() != gone.len()
            || !pads.iter().all(|pad| gone.iter().any(|before| is_same(&before.device, &pad.device)));
        // What was known of those that stayed, until they are named again.
        for pad in &mut pads {
            if let Some(before) = gone.iter().find(|before| is_same(&before.device, &pad.device)) {
                (pad.sdl_name, pad.twin) = (before.sdl_name.clone(), before.twin);
            }
        }
        let present: Vec<String> = pads.iter().map(|pad| place_key(&pad.device)).collect();
        // Published before anything is set up: for the seconds that takes, a new pad is one that is not ready.
        self.pads = pads;
        self.sort();
        // Read and cleared before the test, else a request that comes with a new pad would never be used up.
        let must_redo = std::mem::take(&mut self.must_redo);
        if !is_changed && !must_redo && self.attempts.values().all(|attempt| attempt.left == 0) {
            return None;
        }
        let left = gone.into_iter().filter(|pad| !present.contains(&place_key(&pad.device)));
        Some(
            left.filter_map(|pad| {
                let key = place_key(&pad.device);
                self.attempts.remove(&key);
                Some((self.slots.leave(&key)?, pad.label))
            })
            .collect(),
        )
    }

    /// Gives a place to everybody, and closes the gaps when `may_move`. Gives the devices that are new.
    pub fn seat(&mut self, may_move: bool) -> Vec<PadInfo> {
        if may_move {
            self.slots.close_up();
        }
        let mut arrived = Vec::new();
        for pad in &mut self.pads {
            let key = place_key(&pad.device);
            if self.slots.player_of(&key).is_none() {
                arrived.push(pad.device.clone());
            }
            pad.player = Some(self.slots.take(&key));
        }
        self.sort();
        arrived
    }

    /// Notes what each pad is called, and numbers those with one name: emulators tell them apart so. By the
    /// name and not by the model: three models of Sony have the same one.
    pub fn name(&mut self, names: &[(PadInfo, PadName)]) {
        let mut seen: HashMap<String, u8> = HashMap::new();
        for pad in &mut self.pads {
            let Some((_, name)) = names.iter().find(|(named, _)| named.device == pad.device.device) else {
                continue;
            };
            pad.sdl_name = (name.source != NameSource::Unknown).then(|| name.text.clone());
            let count = seen.entry(name.text.clone()).or_default();
            pad.twin = *count;
            *count += 1;
        }
    }

    /// The pads to set up, each with one attempt already taken: a crash cannot make it endless.
    pub fn due(&mut self) -> Vec<Due> {
        let mut due = Vec::new();
        for pad in &self.pads {
            let Some(player) = pad.player else { continue };
            let footprint = Footprint {
                player,
                model: (pad.device.vendor, pad.device.product),
                name: pad.sdl_name.clone().unwrap_or_else(|| pad.device.name.clone()),
                twin: pad.twin,
                bus: pad.device.bus,
            };
            let key = place_key(&pad.device);
            let left = match self.attempts.get(&key) {
                Some(attempt) if attempt.footprint == footprint => attempt.left,
                _ => ATTEMPTS,
            };
            if left > 0 {
                let attempt = Attempt { footprint: footprint.clone(), left: left - 1 };
                self.attempts.insert(key, attempt);
                due.push(Due { pad: pad.clone(), footprint, is_last_try: left == 1 });
            }
        }
        due
    }

    /// Every emulator took this pad.
    pub fn settle(&mut self, due: &Due) {
        // Another footprint, or none any more: a new setup was asked for meanwhile.
        if let Some(attempt) = self.attempts.get_mut(&place_key(&due.pad.device))
            && attempt.footprint == due.footprint
        {
            attempt.left = 0;
        }
    }

    pub fn redo(&mut self) {
        self.attempts.clear();
        self.must_redo = true;
    }

    /// The names of the pads that are not set up yet.
    pub fn unsettled(&self) -> Vec<String> {
        match self.watch {
            Watch::Off => Vec::new(),
            Watch::Starting => vec!["the first controller scan".to_owned()],
            Watch::On => {
                let is_settled = |pad: &&ConnectedPad| {
                    self.attempts.get(&place_key(&pad.device)).is_some_and(|attempt| attempt.left == 0)
                };
                self.pads.iter().filter(|pad| !is_settled(pad)).map(|pad| pad.label.clone()).collect()
            }
        }
    }

    fn sort(&mut self) {
        self.pads.sort_by_key(|pad| pad.player.unwrap_or(u8::MAX));
    }
}

/// What a place is kept under: the address, which comes back with the pad, else the device.
pub fn place_key(pad: &PadInfo) -> String {
    pad.address.clone().unwrap_or_else(|| pad.device.0.clone())
}

fn is_same(a: &PadInfo, b: &PadInfo) -> bool {
    let identity = |pad: &PadInfo| (place_key(pad), pad.vendor, pad.product, pad.name.clone(), pad.bus);
    identity(a) == identity(b)
}

#[cfg(test)]
#[path = "roster_tests.rs"]
mod tests;
