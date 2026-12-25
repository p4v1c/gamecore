//! Two pads: a Bluetooth DualSense, and a USB one nothing knows. `/api/dev/*`, `n` from 1:
//! `pad-plugged` and `pad-gone` take `{"pad": n}`; `pad-button` `{"pad": n, "button": "south", "down": true}`;
//! `pad-axis` `{"pad": n, "axis": "leftx", "value": 30000}`; `pad-input` the same before any mapping, for the
//! wizard. `pads-connected` changes all the pads at once, to a list written as `contract/fake-pc.json` writes it.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};

use serde::Deserialize;
use serde_json::{Value, json};

use super::controls::{Controls, lock};
use crate::{
    Battery, Bus, Counts, DeviceId, Error, Joystick, Os, PadAxis, PadButton, PadEvent, PadFacts, PadInfo,
    PadReader, RawInput, Result, SdlPad, SdlQuestion, SdlVersion,
};

/// What `contract/python/invented_windows.py` gives every pad with a battery, in percent.
const MIDDLE_LEVEL: u8 = 60;

#[derive(Default)]
struct State {
    pads: Vec<PadInfo>,
    sender: Option<Sender<(DeviceId, PadEvent)>>,
    /// What each SDL says when a test has chosen it.
    sdl2: Option<Vec<SdlPad>>,
    sdl3: Vec<SdlPad>,
}

impl State {
    fn send(&self, device: DeviceId, event: PadEvent) -> Result<()> {
        match &self.sender {
            Some(sender) => sender.send((device, event)).map_err(Error::other),
            None => Ok(()),
        }
    }
}

pub struct FakePads {
    controls: Arc<Controls>,
    state: Arc<Mutex<State>>,
}

fn device(system: Os, number: u64) -> DeviceId {
    DeviceId(match system {
        Os::Linux => format!("/dev/input/event{}", 89 + number),
        Os::Windows => format!("sdl{}", number.saturating_sub(1)),
    })
}

/// The second is the USB pad; every other one a DualSense with an address of its own.
fn pad(system: Os, number: u64) -> PadInfo {
    let device = device(system, number);
    let usual = PadInfo {
        name: "DualSense Wireless Controller".to_owned(),
        vendor: 0x054c,
        product: 0x0ce6,
        address: Some(format!("02:00:00:00:00:{number:02x}")),
        bus: Bus::Bluetooth,
        is_pad: true,
        has_guide: true,
        guid: "050000004c050000e60c000000810000".to_owned(),
        counts: Counts { buttons: 15, axes: 6, hats: 1 },
        rest: vec![0, 0, i16::MIN, 0, 0, i16::MIN],
        path: format!("/fake/{number}"),
        xinput_slot: None,
        battery: Some(match system {
            Os::Linux => Battery { percent: 70, charging: Some(false) },
            Os::Windows => Battery { percent: MIDDLE_LEVEL, charging: None },
        }),
        device,
    };
    if number != 2 {
        return usual;
    }
    PadInfo {
        name: "Invented USB Pad".to_owned(),
        vendor: 0xf00d,
        product: 0x0001,
        address: None,
        bus: Bus::Usb,
        has_guide: false,
        guid: "030000000df000000100000000000000".to_owned(),
        rest: vec![0; 6],
        battery: None,
        ..usual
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
    json!({"name": "Invented USB Pad", "vendor": "f00d", "product": "0001", "bus": 3, "mac": "",
        "guide": false, "battery": null, "charging": false})
}

impl PadFact {
    fn into_pad(self, system: Os, number: u64) -> PadInfo {
        let id = |hex: &str| u16::from_str_radix(hex, 16).unwrap_or_default();
        let (vendor, product) = (id(&self.vendor), id(&self.product));
        let (first, second) = (vendor.swap_bytes(), product.swap_bytes());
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
            has_guide: self.guide,
            guid: format!("{:02x}000000{first:04x}0000{second:04x}000000000000", self.bus),
            rest: vec![0; 6],
            battery: self.battery.map(|percent| match system {
                Os::Linux => Battery { percent, charging: Some(self.charging) },
                // One of four levels, not a figure.
                Os::Windows => Battery { percent: MIDDLE_LEVEL, charging: None },
            }),
            ..pad(system, number)
        }
    }
}

/// As SDL2 answers without having been told: it knows neither, and reads a Sony pad by its own driver.
fn as_sdl2_sees(pad: &PadInfo, hidapi: Option<bool>) -> SdlPad {
    let mut guid = pad.guid.clone();
    if pad.vendor == 0x054c && hidapi != Some(false) {
        guid.replace_range(28..30, "68");
    }
    SdlPad {
        vendor: pad.vendor,
        product: pad.product,
        guid,
        name: pad.name.clone(),
        path: pad.path.clone(),
        address: pad.address.clone(),
        serial: pad.address.clone().unwrap_or_default(),
        axes: pad.counts.axes,
        mapping: String::new(),
        number: None,
    }
}

fn number_of(body: &Value) -> u64 {
    body["pad"].as_u64().unwrap_or(1)
}

fn small(value: &Value) -> u8 {
    value.as_u64().and_then(|value| u8::try_from(value).ok()).unwrap_or(0)
}

fn read_event<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(Error::other)
}

impl FakePads {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let system = controls.system;
        let pads = vec![pad(system, 1), pad(system, 2)];
        let fake = Self {
            controls: controls.clone(),
            state: Arc::new(Mutex::new(State { pads, ..State::default() })),
        };
        fake.on("pad-plugged", json!({"pad": 3}), move |state, body| {
            let mut new = pad(system, number_of(body));
            if let Some(bus) = body.get("bus") {
                new.bus = read_event(bus)?;
            }
            new.is_pad = body["is_pad"] != false;
            let device = new.device.clone();
            state.pads.retain(|pad| pad.device != device);
            state.pads.push(new);
            state.pads.sort_by_key(|pad| pad.device.number());
            state.send(device, PadEvent::Added)
        });
        fake.on("pad-gone", json!({"pad": 1}), move |state, body| {
            let device = device(system, number_of(body));
            state.pads.retain(|pad| pad.device != device);
            state.send(device, PadEvent::Gone)
        });
        fake.on("pads-connected", json!({"pads": [pad_fact_example()]}), move |state, body| {
            let facts: Vec<PadFact> = read_event(&body["pads"])?;
            let pads = (1..).zip(facts).map(|(number, fact)| fact.into_pad(system, number)).collect();
            let before = std::mem::replace(&mut state.pads, pads);
            for gone in before.iter().filter(|pad| !state.pads.contains(pad)) {
                state.send(gone.device.clone(), PadEvent::Gone)?;
            }
            for added in state.pads.iter().filter(|pad| !before.contains(pad)) {
                state.send(added.device.clone(), PadEvent::Added)?;
            }
            Ok(())
        });
        fake.on("pad-button", json!({"pad": 1, "button": "south", "down": true}), move |state, body| {
            let button: PadButton = read_event(&body["button"])?;
            let is_down = body["down"] != false;
            state.send(device(system, number_of(body)), PadEvent::Button { button, is_down })
        });
        fake.on("pad-axis", json!({"pad": 1, "axis": "leftx", "value": 30000}), move |state, body| {
            let axis: PadAxis = read_event(&body["axis"])?;
            let value = read_event(&body["value"])?;
            state.send(device(system, number_of(body)), PadEvent::Axis { axis, value })
        });
        fake.on(
            "pad-input",
            json!({"pad": 1, "kind": "button", "index": 0, "value": 1}),
            move |state, body| {
                let index = small(&body["index"]);
                let input = match body["kind"].as_str() {
                    Some("axis") => RawInput::Axis { index, value: read_event(&body["value"])? },
                    Some("hat") => RawInput::Hat { index, value: small(&body["value"]) },
                    _ => RawInput::Button { index, is_down: body["value"] != 0 },
                };
                state.send(device(system, number_of(body)), PadEvent::Raw(input))
            },
        );
        // `pads` as the library at hand would list them.
        fake.on("sdl-answers", json!({"version": "sdl3", "pads": []}), move |state, body| {
            let pads = read_event(&body["pads"])?;
            match body["version"].as_str() {
                Some("sdl2") => state.sdl2 = Some(pads),
                _ => state.sdl3 = pads,
            }
            Ok(())
        });
        fake
    }

    fn on(
        &self,
        event: &'static str,
        example: Value,
        handler: impl Fn(&mut State, &Value) -> Result<()> + Send + Sync + 'static,
    ) {
        let state = self.state.clone();
        self.controls.on(event, example, move |body| handler(&mut lock(&state), body));
    }
}

impl PadReader for FakePads {
    fn start(&self, _facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>> {
        self.controls.check("pads")?;
        let (sender, receiver) = channel();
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

    fn ask_sdl(&self, question: &SdlQuestion) -> Result<Vec<SdlPad>> {
        self.controls.check("sdl")?;
        // `refuse sdl-in-time`: it is ended when its time is over. The tests do not wait for that.
        self.controls.check("sdl-in-time").map_err(|_| Error::TimedOut)?;
        let state = lock(&self.state);
        Ok(match (question.version, &state.sdl2) {
            (SdlVersion::Sdl3, _) => state.sdl3.clone(),
            (SdlVersion::Sdl2, Some(chosen)) => chosen.clone(),
            (SdlVersion::Sdl2, None) => {
                state.pads.iter().map(|pad| as_sdl2_sees(pad, question.hidapi)).collect()
            }
        })
    }
}

pub struct FakePadFacts {
    controls: Arc<Controls>,
    joysticks: Arc<Mutex<Vec<Joystick>>>,
}

impl FakePadFacts {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let joysticks = Arc::<Mutex<Vec<Joystick>>>::default();
        // As Windows numbers the pads.
        let listed = joysticks.clone();
        controls.on("joysticks", json!({"joysticks": []}), move |body| {
            *lock(&listed) = read_event(&body["joysticks"])?;
            Ok(())
        });
        Self { controls: controls.clone(), joysticks }
    }
}

impl PadFacts for FakePadFacts {
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery> {
        (self.controls.system == Os::Linux).then_some(pad.battery).flatten()
    }

    fn address_of(&self, pad: &PadInfo) -> Option<String> {
        pad.address.clone()
    }

    fn is_ignored(&self, _pad: &PadInfo) -> bool {
        false
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    fn reader_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    fn sdl_library(&self, version: SdlVersion) -> PathBuf {
        PathBuf::from("/fake").join(version.name())
    }

    fn refused_devices(&self) -> Option<(usize, usize)> {
        // `refuse input-devices`: the account is not in the group that reads them.
        Some((usize::from(self.controls.check("input-devices").is_err()), 1))
    }

    fn joysticks(&self, _limit: Duration) -> Result<Vec<Joystick>> {
        self.controls.check("joysticks")?;
        Ok(lock(&self.joysticks).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_of_the_contract_connect_press_and_leave() {
        let controls = Arc::new(Controls::new(Path::new("."), Os::Linux));
        let pads = FakePads::new(&controls);
        controls.happen("pads-connected", &json!({"pads": []})).unwrap();
        let events = pads.start(Arc::new(FakePadFacts::new(&controls))).unwrap();

        controls.happen("pads-connected", &json!({"pads": [pad_fact_example()]})).unwrap();
        assert_eq!(pads.pads()[0].guid, "030000000df000000100000000000000");
        let press = json!({"pad": 1, "kind": "button", "index": 0, "value": 1});
        controls.happen("pad-input", &press).unwrap();
        controls.happen("pads-connected", &json!({"pads": []})).unwrap();

        let sent: Vec<_> = events.try_iter().map(|(_, event)| event).collect();
        let pressed = PadEvent::Raw(RawInput::Button { index: 0, is_down: true });
        assert_eq!(sent, [PadEvent::Added, pressed, PadEvent::Gone]);
    }
}
