//! One pad is connected. `/api/dev/pad-plugged` and `/api/dev/pad-gone` take `{"pad": n}`, and
//! `/api/dev/pad-button` takes `{"pad": n, "button": "south", "down": true}`.
//! `/api/dev/pad-input` is the same before any mapping, for the wizard. `/api/dev/pads-connected` changes all
//! the pads at once, to a list written as `contract/fake-pc.json` writes it.

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};

use serde::Deserialize;
use serde_json::Value;

use super::controls::{Controls, lock};
use crate::{
    Battery, Bus, Counts, DeviceId, Error, Os, PadButton, PadEvent, PadFacts, PadInfo, PadReader, RawInput,
    Result,
};

/// More events than a test sends without reading.
const QUEUE: usize = 256;
/// What `contract/python/invented_windows.py` gives every pad with a battery, in percent.
const MIDDLE_LEVEL: u8 = 60;

#[derive(Default)]
struct State {
    pads: Vec<PadInfo>,
    sender: Option<SyncSender<(DeviceId, PadEvent)>>,
}

impl State {
    fn send(&self, device: DeviceId, event: PadEvent) -> Result<()> {
        match &self.sender {
            Some(sender) => sender.try_send((device, event)).map_err(Error::other),
            None => Ok(()),
        }
    }
}

pub struct FakePads {
    controls: Arc<Controls>,
    state: Arc<Mutex<State>>,
}

fn device_of(body: &Value) -> DeviceId {
    DeviceId(format!("pad{}", body["pad"].as_u64().unwrap_or(1)))
}

/// A Bluetooth DualShock 4.
fn pad(device: DeviceId) -> PadInfo {
    let number = device.0.trim_start_matches("pad").parse::<u8>().unwrap_or(1);
    PadInfo {
        name: "Wireless Controller".to_owned(),
        vendor: 0x054c,
        product: 0x09cc,
        address: Some(format!("02:00:00:00:00:{number:02x}")),
        bus: Bus::Bluetooth,
        is_pad: true,
        has_guide: true,
        guid: "050000004c050000cc09000000810000".to_owned(),
        counts: Counts { buttons: 13, axes: 6, hats: 1 },
        rest: vec![0, 0, i16::MIN, 0, 0, i16::MIN],
        path: format!("/fake/{}", device.0),
        xinput_slot: None,
        battery: Some(Battery { percent: 80, charging: Some(false) }),
        device,
    }
}

impl FakePads {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let state =
            Arc::new(Mutex::new(State { pads: vec![pad(DeviceId("pad1".to_owned()))], sender: None }));

        let plugged = state.clone();
        controls.on("pad-plugged", serde_json::json!({"pad": 2}), move |body| {
            let device = device_of(body);
            let mut state = lock(&plugged);
            state.pads.retain(|pad| pad.device != device);
            state.pads.push(pad(device.clone()));
            state.send(device, PadEvent::Added)
        });
        let gone = state.clone();
        controls.on("pad-gone", serde_json::json!({"pad": 1}), move |body| {
            let device = device_of(body);
            let mut state = lock(&gone);
            state.pads.retain(|pad| pad.device != device);
            state.send(device, PadEvent::Gone)
        });
        let pressed = state.clone();
        controls.on(
            "pad-button",
            serde_json::json!({"pad": 1, "button": "south", "down": true}),
            move |body| {
                let button: PadButton =
                    serde_json::from_value(body["button"].clone()).map_err(Error::other)?;
                let is_down = body["down"] != false;
                lock(&pressed).send(device_of(body), PadEvent::Button { button, is_down })
            },
        );
        let system = controls.system;
        let connected = state.clone();
        controls.on("pads-connected", serde_json::json!({"pads": [pad_fact_example()]}), move |body| {
            let facts: Vec<PadFact> = serde_json::from_value(body["pads"].clone()).map_err(Error::other)?;
            let pads: Vec<_> =
                facts.into_iter().enumerate().map(|(index, fact)| fact.into_pad(index, system)).collect();
            let mut state = lock(&connected);
            let before = std::mem::replace(&mut state.pads, pads);
            for gone in before.iter().filter(|pad| !state.pads.contains(pad)) {
                state.send(gone.device.clone(), PadEvent::Gone)?;
            }
            for added in state.pads.iter().filter(|pad| !before.contains(pad)) {
                state.send(added.device.clone(), PadEvent::Added)?;
            }
            Ok(())
        });
        let input = state.clone();
        controls.on(
            "pad-input",
            serde_json::json!({"pad": 1, "kind": "button", "index": 0, "value": 1}),
            move |body| {
                let raw = raw_input(body).ok_or_else(|| Error::other("no such input"))?;
                lock(&input).send(device_of(body), PadEvent::Raw(raw))
            },
        );
        Self { controls: controls.clone(), state }
    }
}

/// A pad of `contract/fake-pc.json`.
#[derive(Deserialize)]
struct PadFact {
    name: String,
    vendor: String,
    product: String,
    /// As the kernel numbers it: 3 is USB, 5 is Bluetooth.
    bus: u8,
    /// Empty without one.
    mac: String,
    guide: bool,
    battery: Option<u8>,
    charging: bool,
}

fn pad_fact_example() -> Value {
    serde_json::json!({"name": "Invented USB Pad", "vendor": "f00d", "product": "0001", "bus": 3, "mac": "",
        "guide": false, "battery": null, "charging": false})
}

impl PadFact {
    fn into_pad(self, index: usize, system: Os) -> PadInfo {
        let number = |hex: &str| u16::from_str_radix(hex, 16).unwrap_or_default();
        let (vendor, product) = (number(&self.vendor), number(&self.product));
        let battery = self.battery.map(|percent| Battery {
            // Windows says one of four levels, not a figure.
            percent: if system == Os::Windows { MIDDLE_LEVEL } else { percent },
            charging: Some(self.charging),
        });
        PadInfo {
            name: self.name,
            vendor,
            product,
            address: (!self.mac.is_empty()).then_some(self.mac),
            bus: match self.bus {
                3 => Bus::Usb,
                5 => Bus::Bluetooth,
                _ => Bus::Other,
            },
            is_pad: true,
            has_guide: self.guide,
            guid: format!(
                "{:02x}000000{:04x}0000{:04x}000000000000",
                self.bus,
                vendor.swap_bytes(),
                product.swap_bytes()
            ),
            counts: Counts { buttons: 15, axes: 6, hats: 0 },
            rest: vec![0; 6],
            path: match system {
                Os::Linux => format!("/dev/input/event{}", 90 + index),
                Os::Windows => format!("sdl{index}"),
            },
            xinput_slot: None,
            battery,
            device: DeviceId(format!("pad{}", index + 1)),
        }
    }
}

fn raw_input(body: &Value) -> Option<RawInput> {
    let index = body["index"].as_u64()?.try_into().ok()?;
    let value = body["value"].as_i64()?;
    match body["kind"].as_str()? {
        "button" => Some(RawInput::Button { index, is_down: value != 0 }),
        "axis" => Some(RawInput::Axis { index, value: value.try_into().ok()? }),
        "hat" => Some(RawInput::Hat { index, value: value.try_into().ok()? }),
        _ => None,
    }
}

impl PadReader for FakePads {
    fn start(&self, _facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>> {
        self.controls.check("pads")?;
        let (sender, receiver) = sync_channel(QUEUE);
        lock(&self.state).sender = Some(sender);
        Ok(receiver)
    }

    fn pads(&self) -> Vec<PadInfo> {
        lock(&self.state).pads.clone()
    }

    fn load_mappings(&self, file: &Path) -> Result<()> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.controls.act("pads", format!("load {name}"))
    }
}

pub struct FakePadFacts {
    controls: Arc<Controls>,
}

impl FakePadFacts {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl PadFacts for FakePadFacts {
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery> {
        (self.controls.system == Os::Linux).then_some(pad.battery).flatten()
    }

    fn is_ignored(&self, pad: &PadInfo) -> bool {
        pad.name == "gamecore-virtual-pad"
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_of_the_contract_connect_press_and_leave() {
        let controls = Arc::new(Controls::new(Path::new("."), Os::Linux));
        let pads = FakePads::new(&controls);
        controls.happen("pads-connected", &serde_json::json!({"pads": []})).unwrap();
        let events = pads.start(Arc::new(FakePadFacts::new(&controls))).unwrap();

        controls.happen("pads-connected", &serde_json::json!({"pads": [pad_fact_example()]})).unwrap();
        assert_eq!(pads.pads()[0].guid, "030000000df000000100000000000000");
        assert_eq!(pads.pads()[0].path, "/dev/input/event90");
        let press = serde_json::json!({"pad": 1, "kind": "button", "index": 0, "value": 1});
        controls.happen("pad-input", &press).unwrap();
        controls.happen("pads-connected", &serde_json::json!({"pads": []})).unwrap();

        let sent: Vec<_> = events.try_iter().map(|(_, event)| event).collect();
        let pressed = PadEvent::Raw(RawInput::Button { index: 0, is_down: true });
        assert_eq!(sent, [PadEvent::Added, pressed, PadEvent::Gone]);
    }
}
